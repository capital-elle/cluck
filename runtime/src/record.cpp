#include "record.h"
#include "runtime.h"

#include <gc.h>

#include <bit>
#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>

namespace
{
[[noreturn]] void record_failure(const char *message)
{
    std::fprintf(stderr, "CLU record runtime: %s\n", message);
    std::abort();
}

// Allocate `field_count` zero-initialized 8-byte slots for a record or struct.
// Records and structs always have at least one field, so a non-positive count
// or an invalid boolean flag indicates a compiler bug and aborts.
uint32_t allocate_fields(clu_slot *out, int64_t field_count, uint8_t pointer_free)
{
    if (field_count <= 0) {
        record_failure("invalid field_count (expected >= 1)");
    }
    if (pointer_free != 0 && pointer_free != 1) {
        record_failure("invalid pointer_free flag (expected 0 or 1)");
    }
    constexpr uint64_t max_fields = std::numeric_limits<size_t>::max() / sizeof(clu_slot);
    if (static_cast<uint64_t>(field_count) > max_fields) {
        return cluck::fail_out_of_memory(out);
    }
    const size_t bytes = static_cast<size_t>(field_count) * sizeof(clu_slot);
    void *object = pointer_free != 0 ? GC_MALLOC_ATOMIC(bytes) : GC_MALLOC(bytes);
    if (object == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    if (pointer_free != 0) {
        // GC_MALLOC zeroes memory, while GC_MALLOC_ATOMIC does not; zeroing
        // keeps unused upper bytes of 1-byte fields deterministic.
        std::memset(object, 0, bytes);
    }
    out[0].p = object;
    return CLU_RT_NORMAL;
}
} // namespace

extern "C" uint32_t CLU_RT_record_constructor_new(clu_slot *out, int64_t field_count,
                                                  uint8_t pointer_free)
{
    return allocate_fields(out, field_count, pointer_free);
}

extern "C" uint32_t CLU_RT_struct_constructor_new(clu_slot *out, int64_t field_count,
                                                  uint8_t pointer_free)
{
    return allocate_fields(out, field_count, pointer_free);
}

namespace
{
using cluck::Instance;
using cluck::RoutineRecord;
using cluck::TypeDescriptor;

uint64_t selector(const Instance &inst)
{
    uint64_t index = inst.actuals[0].word;
    if (index >= inst.enclosing->actual_count / 2) {
        record_failure("invalid component index");
    }
    return index;
}

// Constructed type actuals alternate a field name and its type descriptor.
const TypeDescriptor &component(const Instance &owner, uint64_t index)
{
    if (index >= owner.actual_count / 2) {
        record_failure("invalid component index");
    }
    return *reinterpret_cast<const TypeDescriptor *>(owner.actuals[2 * index + 1].word);
}

uint64_t load(const clu_slot &slot, const TypeDescriptor &type)
{
    if (type.width == 1) {
        return slot.b;
    }
    uint64_t word;
    std::memcpy(&word, &slot, sizeof(word));
    return word;
}

void store(clu_slot &slot, const TypeDescriptor &type, uint64_t word)
{
    if (type.width == 1) {
        slot.b = static_cast<uint8_t>(word);
    } else {
        std::memcpy(&slot, &word, sizeof(word));
    }
}

uint32_t check_status(uint32_t status, clu_slot *out, const clu_slot &result)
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
        word = load(result, type);
    }
    return status;
}

uint32_t allocate_object(clu_slot *out, const Instance &owner, uint64_t size)
{
    bool pointer_free = true;
    for (uint64_t i = 0; i < owner.actual_count / 2; ++i) {
        if (component(owner, i).possible_pointer) {
            pointer_free = false;
            break;
        }
    }
    return allocate_fields(out, static_cast<int64_t>(size), pointer_free);
}
} // namespace

extern "C" uint32_t CLU_RT_fields_compare(clu_slot *out, Instance *inst, uint64_t left,
                                          uint64_t right)
{
    const auto *a = reinterpret_cast<const clu_slot *>(left);
    const auto *b = reinterpret_cast<const clu_slot *>(right);
    const Instance &owner = *inst->enclosing;
    for (uint64_t i = 0; i < owner.actual_count / 2; ++i) {
        const auto &type = component(owner, i);
        uint32_t status = compare(out, *inst->operations[i], load(a[i], type), load(b[i], type));
        if (status != CLU_NORMAL || !out->b) {
            return status;
        }
    }
    out->b = 1;
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_fields_copy(clu_slot *out, Instance *inst, uint64_t source)
{
    const Instance &owner = *inst->enclosing;
    uint64_t count = owner.actual_count / 2;
    // Appendix II.9 starts with copy1. A callback can mutate the original.
    clu_slot object;
    if (CLU_RT_shallow_copy(&object, inst, source) != CLU_NORMAL) {
        *out = object;
        return CLU_FAILURE;
    }
    auto *fields = static_cast<clu_slot *>(object.p);
    for (uint64_t i = 0; i < count; ++i) {
        const auto &type = component(owner, i);
        uint64_t word;
        if (copy(out, *inst->operations[i], type, load(fields[i], type), word) != CLU_NORMAL) {
            return CLU_FAILURE;
        }
        store(fields[i], type, word);
    }
    *out = object;
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_tagged_compare(clu_slot *out, Instance *inst, uint64_t left,
                                          uint64_t right)
{
    const auto *a = reinterpret_cast<const clu_slot *>(left);
    const auto *b = reinterpret_cast<const clu_slot *>(right);
    if (a[0].i != b[0].i) {
        out->b = 0;
        return CLU_NORMAL;
    }
    uint64_t tag = static_cast<uint64_t>(a[0].i);
    const auto &type = component(*inst->enclosing, tag);
    return compare(out, *inst->operations[tag], load(a[1], type), load(b[1], type));
}

extern "C" uint32_t CLU_RT_tagged_copy(clu_slot *out, Instance *inst, uint64_t source)
{
    const auto *a = reinterpret_cast<const clu_slot *>(source);
    const int64_t saved = a[0].i;
    uint64_t tag = static_cast<uint64_t>(saved);
    const auto &type = component(*inst->enclosing, tag);
    uint64_t word;
    if (copy(out, *inst->operations[tag], type, load(a[1], type), word) != CLU_NORMAL) {
        return CLU_FAILURE;
    }
    if (allocate_object(out, *inst->enclosing, 2) != CLU_NORMAL) {
        return CLU_FAILURE;
    }
    auto *result = static_cast<clu_slot *>(out->p);
    result[0].i = saved;
    std::memcpy(&result[1], &word, sizeof(word));
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_fields_get(clu_slot *out, Instance *inst, uint64_t source)
{
    uint64_t index = selector(*inst);
    const auto &type = component(*inst->enclosing, index);
    store(*out, type, load(reinterpret_cast<const clu_slot *>(source)[index], type));
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_fields_set(clu_slot *, Instance *inst, uint64_t dest, uint64_t value)
{
    uint64_t index = selector(*inst);
    const auto &type = component(*inst->enclosing, index);
    store(reinterpret_cast<clu_slot *>(dest)[index], type, value);
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_shallow_copy(clu_slot *out, Instance *inst, uint64_t source)
{
    const Instance &owner = *inst->enclosing;
    bool tagged = owner.definition == &CLU_RT_definition_oneof ||
                  owner.definition == &CLU_RT_definition_variant;
    uint64_t count = tagged ? 2 : owner.actual_count / 2;
    if (allocate_object(out, owner, count) != CLU_NORMAL) {
        return CLU_FAILURE;
    }
    std::memcpy(out->p, reinterpret_cast<const void *>(source), count * sizeof(clu_slot));
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_fields_replace(clu_slot *out, Instance *inst, uint64_t source,
                                          uint64_t value)
{
    if (CLU_RT_shallow_copy(out, inst, source) != CLU_NORMAL) {
        return CLU_FAILURE;
    }
    return CLU_RT_fields_set(out, inst, reinterpret_cast<uintptr_t>(out->p), value);
}

extern "C" uint32_t CLU_RT_tagged_change(clu_slot *, Instance *inst, uint64_t dest, uint64_t value)
{
    auto *pair = reinterpret_cast<clu_slot *>(dest);
    uint64_t index = selector(*inst);
    if (component(*inst->enclosing, index).width == 1) {
        value = static_cast<uint8_t>(value);
    }
    pair[0].i = static_cast<int64_t>(index);
    std::memcpy(&pair[1], &value, sizeof(value));
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_tagged_make(clu_slot *out, Instance *inst, uint64_t value)
{
    if (allocate_object(out, *inst->enclosing, 2) != CLU_NORMAL) {
        return CLU_FAILURE;
    }
    return CLU_RT_tagged_change(out, inst, reinterpret_cast<uintptr_t>(out->p), value);
}

extern "C" uint32_t CLU_RT_tagged_is(clu_slot *out, Instance *inst, uint64_t source)
{
    const auto *pair = reinterpret_cast<const clu_slot *>(source);
    out->b = pair[0].i == static_cast<int64_t>(selector(*inst));
    return CLU_NORMAL;
}

extern "C" uint32_t CLU_RT_tagged_value(clu_slot *out, Instance *inst, uint64_t source)
{
    const auto *pair = reinterpret_cast<const clu_slot *>(source);
    if (pair[0].i != static_cast<int64_t>(selector(*inst))) {
        return CLU_FIRST_SIGNAL; // wrong_tag
    }
    const auto &type = component(*inst->enclosing, selector(*inst));
    store(*out, type, load(pair[1], type));
    return CLU_NORMAL;
}
