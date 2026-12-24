#include "instance.h"
#include "runtime.h"
#include "string_internal.h"

#include <gc.h>

#include <bit>
#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <cstring>

extern "C"
{
    const cluck::TypeDescriptor CLU_RT_type_null = {.width = 1, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_bool = {.width = 1, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_int = {.width = 8, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_real = {.width = 8, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_char = {.width = 1, .possible_pointer = 0};
    const cluck::TypeDescriptor CLU_RT_type_string = {.width = 8, .possible_pointer = 1};
    const cluck::TypeDescriptor CLU_RT_type_date = {.width = 8, .possible_pointer = 1};
    const cluck::TypeDescriptor CLU_RT_type_file_name = {.width = 8, .possible_pointer = 1};
    const cluck::TypeDescriptor CLU_RT_type_stream = {.width = 8, .possible_pointer = 1};
    const cluck::TypeDescriptor CLU_RT_type_istream = {.width = 8, .possible_pointer = 1};
    const cluck::TypeDescriptor CLU_RT_type_any = {.width = 8, .possible_pointer = 1};

    const cluck::Definition CLU_RT_definition_array = {.entry = nullptr, .private_size = 0};
    const cluck::Definition CLU_RT_definition_sequence = {.entry = nullptr, .private_size = 0};
    const cluck::Definition CLU_RT_definition_record = {.entry = nullptr, .private_size = 0};
    const cluck::Definition CLU_RT_definition_struct = {.entry = nullptr, .private_size = 0};
    const cluck::Definition CLU_RT_definition_oneof = {.entry = nullptr, .private_size = 0};
    const cluck::Definition CLU_RT_definition_variant = {.entry = nullptr, .private_size = 0};
    const cluck::Definition CLU_RT_definition_proctype = {.entry = nullptr, .private_size = 0};
    const cluck::Definition CLU_RT_definition_itertype = {.entry = nullptr, .private_size = 0};
}

namespace
{
using cluck::Actual;
using cluck::ActualKind;
using cluck::Instance;

[[noreturn]] void instance_failure(const char *message)
{
    std::fprintf(stderr, "cluck: internal error: %s\n", message);
    std::abort();
}

// A word that isn't in this form would let two equal keys differ.
void check_actual(const Actual &actual)
{
    bool valid = false;
    switch (actual.kind) {
    case ActualKind::Type:
    case ActualKind::String:
        valid = actual.word != 0;
        break;
    case ActualKind::Int:
    case ActualKind::Real:
        valid = true;
        break;
    case ActualKind::Bool:
        valid = actual.word <= 1;
        break;
    case ActualKind::Char:
        valid = actual.word <= 0xff;
        break;
    case ActualKind::Null:
        valid = actual.word == 0;
        break;
    }
    if (!valid) {
        instance_failure("invalid actual parameter");
    }
}

// Appendix II.4 makes -0.0 equal to 0.0, so both select one instance.
uint64_t canonical_word(const Actual &actual)
{
    constexpr uint64_t negative_zero = uint64_t{1} << 63;
    if (actual.kind == ActualKind::Real && actual.word == negative_zero) {
        return 0;
    }
    return actual.word;
}

const cluck::RuntimeString *string_of(const Actual &actual)
{
    return reinterpret_cast<const cluck::RuntimeString *>(static_cast<uintptr_t>(actual.word));
}

uint64_t mix(uint64_t hash, uint64_t value)
{
    return hash ^ (value + 0x9e3779b97f4a7c15 + (hash << 6) + (hash >> 2));
}

uint64_t hash_key(const cluck::Definition *definition, const Instance *enclosing,
                  const Actual *actuals, uint64_t actual_count)
{
    uint64_t hash =
        mix(reinterpret_cast<uintptr_t>(definition), reinterpret_cast<uintptr_t>(enclosing));
    for (uint64_t i = 0; i < actual_count; ++i) {
        const Actual &actual = actuals[i];
        check_actual(actual);
        hash = mix(hash, static_cast<uint64_t>(actual.kind));
        if (actual.kind == ActualKind::String) {
            const cluck::RuntimeString *string = string_of(actual);
            const uint8_t *bytes = cluck::string_bytes(string);
            hash = mix(hash, static_cast<uint64_t>(string->size));
            for (int64_t j = 0; j < string->size; ++j) {
                hash = mix(hash, bytes[j]);
            }
        } else {
            hash = mix(hash, canonical_word(actual));
        }
    }
    return hash;
}

bool same_actual(const Actual &stored, const Actual &actual)
{
    if (stored.kind != actual.kind) {
        return false;
    }
    if (actual.kind != ActualKind::String) {
        return stored.word == canonical_word(actual);
    }
    const cluck::RuntimeString *a = string_of(stored);
    const cluck::RuntimeString *b = string_of(actual);
    return a->size == b->size &&
           std::memcmp(cluck::string_bytes(a), cluck::string_bytes(b),
                       static_cast<size_t>(a->size)) == 0;
}

bool same_key(const Instance *instance, uint64_t hash, const cluck::Definition *definition,
              const Instance *enclosing, const Actual *actuals, uint64_t actual_count)
{
    if (instance->hash != hash || instance->definition != definition ||
        instance->enclosing != enclosing || instance->actual_count != actual_count) {
        return false;
    }
    for (uint64_t i = 0; i < actual_count; ++i) {
        if (!same_actual(instance->actuals[i], actuals[i])) {
            return false;
        }
    }
    return true;
}

// The collector scans static storage, so these pointers keep the table and
// every instance in it alive.
constexpr uint64_t initial_bucket_count = 64;
Instance *initial_buckets[initial_bucket_count];
Instance **buckets = initial_buckets;
uint64_t bucket_count = initial_bucket_count;
uint64_t instance_count = 0;

// Doubles the buckets once there are as many instances. If that allocation
// fails, the chains just grow longer.
void grow_if_full()
{
    if (instance_count < bucket_count) {
        return;
    }
    const uint64_t new_count = bucket_count * 2;
    auto **new_buckets = static_cast<Instance **>(GC_MALLOC(new_count * sizeof(Instance *)));
    if (new_buckets == nullptr) {
        return;
    }
    for (uint64_t i = 0; i < bucket_count; ++i) {
        Instance *instance = buckets[i];
        while (instance != nullptr) {
            Instance *next = instance->next;
            Instance *&head = new_buckets[instance->hash & (new_count - 1)];
            instance->next = head;
            head = instance;
            instance = next;
        }
    }
    buckets = new_buckets;
    bucket_count = new_count;
}

// One allocation holds the instance and its copies of the actuals and
// operations, so a failed allocation leaves nothing half made.
Instance *new_instance(uint64_t hash, const cluck::Definition *definition,
                       Instance *enclosing, const Actual *actuals, uint64_t actual_count,
                       const cluck::RoutineRecord *const *operations, uint64_t operation_count)
{
    constexpr uint64_t max_count = (SIZE_MAX - sizeof(Instance)) / (2 * sizeof(Actual));
    if (actual_count > max_count || operation_count > max_count) {
        return nullptr;
    }
    const size_t bytes = sizeof(Instance) + actual_count * sizeof(Actual) +
                         operation_count * sizeof(cluck::RoutineRecord *);
    auto *instance = static_cast<Instance *>(GC_MALLOC(bytes));
    if (instance == nullptr) {
        return nullptr;
    }
    auto *actual_copies = reinterpret_cast<Actual *>(instance + 1);
    for (uint64_t i = 0; i < actual_count; ++i) {
        actual_copies[i] = {.kind = actuals[i].kind, .word = canonical_word(actuals[i])};
    }
    auto *operation_copies =
        reinterpret_cast<const cluck::RoutineRecord **>(actual_copies + actual_count);
    for (uint64_t i = 0; i < operation_count; ++i) {
        operation_copies[i] = operations[i];
    }

    instance->definition = definition;
    instance->enclosing = enclosing;
    instance->actuals = actual_copies;
    instance->operations = operation_copies;
    if (definition->entry == nullptr) {
        // A cluster or constructed type's value is a full word that can hold a
        // pointer.
        instance->type = {.width = 8, .possible_pointer = 1};
    } else {
        instance->record = {.entry = definition->entry, .instance = instance};
    }
    instance->hash = hash;
    instance->actual_count = actual_count;
    return instance;
}
} // namespace

extern "C" uint32_t CLU_RT_find_instance(clu_slot *out, const cluck::Definition *definition,
                                         Instance *enclosing, const Actual *actuals,
                                         uint64_t actual_count,
                                         const cluck::RoutineRecord *const *operations,
                                         uint64_t operation_count)
{
    const uint64_t hash = hash_key(definition, enclosing, actuals, actual_count);
    for (Instance *instance = buckets[hash & (bucket_count - 1)]; instance != nullptr;
         instance = instance->next) {
        if (same_key(instance, hash, definition, enclosing, actuals, actual_count)) {
            out[0].p = instance;
            return CLU_RT_NORMAL;
        }
    }

    Instance *instance = new_instance(hash, definition, enclosing, actuals, actual_count,
                                      operations, operation_count);
    if (instance == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    grow_if_full();
    Instance *&head = buckets[hash & (bucket_count - 1)];
    instance->next = head;
    head = instance;
    ++instance_count;
    out[0].p = instance;
    return CLU_RT_NORMAL;
}

// The block can hold pointers to CLU values, so the collector scans it.
extern "C" uint32_t CLU_RT_instance_block(clu_slot *out, Instance *instance)
{
    if (instance->block == nullptr) {
        const uint64_t size = instance->definition->private_size;
        if (size == 0) {
            instance_failure("instance has no private block");
        }
        void *block = GC_MALLOC(size);
        if (block == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
        instance->block = block;
    }
    out[0].p = instance->block;
    return CLU_RT_NORMAL;
}

namespace cluck
{
static uint32_t check_status(uint32_t status, clu_slot *out, const clu_slot &result)
{
    if (status == CLU_FAILURE) {
        out->p = result.p;
    } else if (status != CLU_NORMAL) {
        CLU_RT_bad_status(status);
    }
    return status;
}

// Neither signature declares signals, so one slot holds the result or failure.
uint32_t compare(clu_slot *out, const RoutineRecord &op, uint64_t left, uint64_t right)
{
    using Entry = uint32_t (*)(clu_slot *, Instance *, uint64_t, uint64_t);
    auto entry = std::bit_cast<Entry>(op.entry);
    clu_slot result;
    uint32_t status = entry(&result, op.instance, left, right);
    if (check_status(status, out, result) == CLU_NORMAL) {
        out->b = result.b != 0;
    }
    return status;
}

uint32_t copy(clu_slot *out, const RoutineRecord &op, const TypeDescriptor &type, uint64_t arg,
              uint64_t &word)
{
    using Entry = uint32_t (*)(clu_slot *, Instance *, uint64_t);
    auto entry = std::bit_cast<Entry>(op.entry);
    clu_slot result;
    uint32_t status = entry(&result, op.instance, arg);
    if (check_status(status, out, result) == CLU_NORMAL) {
        word = load_word(result, type);
    }
    return status;
}
} // namespace cluck
