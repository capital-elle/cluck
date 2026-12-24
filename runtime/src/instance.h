#ifndef CLUCK_INSTANCE_H
#define CLUCK_INSTANCE_H

#include "outcome.h"

#include <cstdint>
#include <cstring>

// Type descriptors and instances, which shared generic code reads for one
// choice of type and constant parameters. cluck_internals/type-parameters.md
// describes the design. Generated code reads these structures directly, so
// their layouts are part of the compiler/runtime contract.
namespace cluck
{
struct TypeDescriptor
{
    // The bytes a value occupies in a slot, and in array or sequence storage:
    // 1 for bool, char and null, and 8 for everything else.
    uint8_t width;
    // 1 if a value of this type can be a collector pointer, else 0. A record
    // or struct can skip scanning when no field's type sets this. Arrays scan
    // all 8-byte storage regardless.
    uint8_t possible_pointer;
};
static_assert(sizeof(TypeDescriptor) == 2);

// The word for a value of type `type` at the start of `slot`. A one-byte value
// defines only the slot's first byte.
inline uint64_t load_word(const clu_slot &slot, const TypeDescriptor &type)
{
    if (type.width == 1) {
        return slot.b;
    }
    uint64_t word;
    std::memcpy(&word, &slot, sizeof(word));
    return word;
}

inline void store_word(clu_slot &slot, const TypeDescriptor &type, uint64_t word)
{
    if (type.width == 1) {
        slot.b = static_cast<uint8_t>(word);
    } else {
        std::memcpy(&slot, &word, sizeof(word));
    }
}

struct Instance;

// A procedure or iterator value points to its routine's one record, so
// comparing two values compares addresses. src/codegen/routine_value.rs
// builds the same layout.
struct RoutineRecord
{
    const void *entry;
    Instance *instance;
};
static_assert(sizeof(RoutineRecord) == 16);

uint32_t compare(clu_slot *out, const RoutineRecord &op, uint64_t left, uint64_t right);
uint32_t copy(clu_slot *out, const RoutineRecord &op, const TypeDescriptor &type, uint64_t arg,
              uint64_t &word);

// A parameterized procedure, iterator or cluster, or a type generator such as
// array. Its address identifies it, so each has exactly one. The module that
// defines a CLU routine or cluster emits its definition, and libcluck supplies
// the type generators and force below.
struct Definition
{
    // The shared entry of a procedure or iterator. Null for a cluster or type
    // generator, whose instances are types.
    const void *entry;
    // The bytes in each instance's private block, which holds its own
    // variables, their assignment bits and its caches of other instances.
    // Only the defining module knows the layout. Zero for no block.
    uint64_t private_size;
};
static_assert(sizeof(Definition) == 16);

enum class ActualKind : uint64_t
{
    Type = 0,
    Int = 1,
    Real = 2,
    Bool = 3,
    Char = 4,
    String = 5,
    Null = 6,
};

// One actual parameter. The word holds a TypeDescriptor pointer, a string
// pointer, an int, the bits of a real, or a zero-extended bool, char or null.
// A type generator's actuals are whatever the compiler uses to spell the
// constructed type, such as field names and their types for a record.
struct Actual
{
    ActualKind kind;
    uint64_t word;
};
static_assert(sizeof(Actual) == 16);

// One definition's instance for one choice of actuals and, for an operation
// of a parameterized cluster, the cluster's instance. Instances live until the
// program exits.
struct Instance
{
    const Definition *definition;
    // The owner instance for a cluster or built-in operation, else null.
    Instance *enclosing;
    // A copy of the actuals in order, with a real's -0.0 stored as 0.0.
    const Actual *actuals;
    // Cluster routines start with inherited requirements, then their own.
    // Constructed operations have one entry per component when needed.
    // The first lookup supplies the table and later lookups ignore theirs.
    const RoutineRecord *const *operations;
    // The private block, null until CLU_RT_instance_block allocates it.
    void *block;
    // The initialization flag, which is 0 in a new instance. Generated code
    // sets it to 1 before running own initializers.
    uint8_t started;
    // The type this instance denotes, when the definition is a cluster or type
    // generator.
    TypeDescriptor type;
    // The routine's canonical record, when the definition is a routine.
    RoutineRecord record;

    // The table's bookkeeping, which generated code doesn't read.
    Instance *next;
    uint64_t hash;
    uint64_t actual_count;
};
} // namespace cluck

extern "C"
{
    // Private compiler/runtime symbols, not for native code. The address of a
    // descriptor identifies its type, so each built-in type has exactly one.
    extern const cluck::TypeDescriptor CLU_RT_type_null;
    extern const cluck::TypeDescriptor CLU_RT_type_bool;
    extern const cluck::TypeDescriptor CLU_RT_type_int;
    extern const cluck::TypeDescriptor CLU_RT_type_real;
    extern const cluck::TypeDescriptor CLU_RT_type_char;
    extern const cluck::TypeDescriptor CLU_RT_type_string;
    extern const cluck::TypeDescriptor CLU_RT_type_date;
    extern const cluck::TypeDescriptor CLU_RT_type_file_name;
    extern const cluck::TypeDescriptor CLU_RT_type_stream;
    extern const cluck::TypeDescriptor CLU_RT_type_istream;
    extern const cluck::TypeDescriptor CLU_RT_type_any;

    extern const cluck::Definition CLU_RT_definition_array;
    extern const cluck::Definition CLU_RT_definition_sequence;
    extern const cluck::Definition CLU_RT_definition_record;
    extern const cluck::Definition CLU_RT_definition_struct;
    extern const cluck::Definition CLU_RT_definition_oneof;
    extern const cluck::Definition CLU_RT_definition_variant;
    extern const cluck::Definition CLU_RT_definition_proctype;
    extern const cluck::Definition CLU_RT_definition_itertype;
    extern const cluck::Definition CLU_RT_definition_force;

    // Puts in out[0].p the instance of `definition` for `enclosing` and the
    // `actual_count` actuals, creating it on the first lookup with the
    // `operation_count` routines in `operations`. Two lookups return the same
    // instance when their keys match: the same definition and enclosing
    // instance, and actuals of the same kinds in the same order with equal
    // values. Strings are equal when their bytes are, and 0.0 equals -0.0.
    // Signals failure("out of memory") if a new instance can't be allocated,
    // and a later lookup can try again.
    uint32_t CLU_RT_find_instance(clu_slot *out, const cluck::Definition *definition,
                                  cluck::Instance *enclosing, const cluck::Actual *actuals,
                                  uint64_t actual_count,
                                  const cluck::RoutineRecord *const *operations,
                                  uint64_t operation_count);

    // Puts in out[0].p the private block of `instance`, first allocating its
    // definition's private_size zeroed bytes if the instance has no block yet.
    // Signals failure("out of memory") if that allocation fails, leaving the
    // instance without a block so that a later call can try again.
    uint32_t CLU_RT_instance_block(clu_slot *out, cluck::Instance *instance);
}

#endif
