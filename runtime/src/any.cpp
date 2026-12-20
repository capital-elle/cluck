#include "any.h"

#include <gc.h>

#include <cstdint>

// The word can hold a pointer to the object, so the collector scans the box.
extern "C" uint32_t CLU_RT_box_any(clu_slot *out, const cluck::TypeDescriptor *type,
                                   uint64_t word)
{
    if (type == &CLU_RT_type_any) {
        cluck::store_word(out[0], *type, word);
        return CLU_RT_NORMAL;
    }
    auto *box = static_cast<cluck::Any *>(GC_MALLOC(sizeof(cluck::Any)));
    if (box == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    *box = {.type = type, .value = word};
    out[0].p = box;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_force(clu_slot *out, const cluck::TypeDescriptor *target, uint64_t any)
{
    if (target == &CLU_RT_type_any) {
        cluck::store_word(out[0], *target, any);
        return CLU_RT_NORMAL;
    }
    const auto *box = reinterpret_cast<const cluck::Any *>(static_cast<uintptr_t>(any));
    if (box->type != target) {
        return CLU_RT_FIRST_SIGNAL;
    }
    cluck::store_word(out[0], *target, box->value);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_force_entry(clu_slot *out, cluck::Instance *instance, uint64_t any)
{
    const auto target = static_cast<uintptr_t>(instance->actuals[0].word);
    return CLU_RT_force(out, reinterpret_cast<const cluck::TypeDescriptor *>(target), any);
}

extern "C" const cluck::Definition CLU_RT_definition_force = {
    .entry = reinterpret_cast<const void *>(CLU_RT_force_entry), .private_size = 0};
