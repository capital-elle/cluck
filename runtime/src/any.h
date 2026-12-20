#ifndef CLUCK_ANY_H
#define CLUCK_ANY_H

#include "instance.h"

#include <cstdint>

namespace cluck
{
// What a value of type any points to (CLU section 7.7). A box is never
// changed, so assigning an any shares it.
struct Any
{
    // The type of the object, which is never any itself.
    const TypeDescriptor *type;
    // The object as a word, with a one-byte value zero-extended.
    uint64_t value;
};
static_assert(sizeof(Any) == 16);
} // namespace cluck

extern "C"
{
    // Private compiler/runtime entry points, not for native code. An any is
    // passed as a word, like every argument of a routine value.

    // Puts in out[0].p an any for the object `word` of type `type`. If `type`
    // is any, as it can be for a type parameter, that is `word` itself.
    // Signals failure("out of memory") if a new box can't be allocated.
    uint32_t CLU_RT_box_any(clu_slot *out, const cluck::TypeDescriptor *type, uint64_t word);

    // force[target] (CLU section 10.11). Puts the object that `any` holds in
    // out[0] at the width of `target`, or signals wrong_type and leaves `out`
    // unchanged if it has another type. Every object belongs to any, so
    // force[any] gives back `any`.
    uint32_t CLU_RT_force(clu_slot *out, const cluck::TypeDescriptor *target, uint64_t any);

    // The entry of force[t] as a procedure value. The instance's one actual is
    // the target type.
    uint32_t CLU_RT_force_entry(clu_slot *out, cluck::Instance *instance, uint64_t any);
}

#endif
