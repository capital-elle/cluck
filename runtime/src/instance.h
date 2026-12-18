#ifndef CLUCK_INSTANCE_H
#define CLUCK_INSTANCE_H

#include "outcome.h"

#include <cstdint>

// Type descriptors, which shared generic code reads to handle a value it only
// holds as a word. cluck_internals/type-parameters.md describes the design.
// Generated code reads these structures directly, so their layouts are part of
// the compiler/runtime contract.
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
    extern const cluck::TypeDescriptor CLU_RT_type_stream;
}

#endif
