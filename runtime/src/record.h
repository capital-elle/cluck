#ifndef CLUCK_RECORD_H
#define CLUCK_RECORD_H

#include "instance.h"

#include <cstdint>

namespace cluck
{
const TypeDescriptor &component(const Instance &owner, uint64_t index);
uint32_t allocate_object(clu_slot *out, const Instance &owner, uint64_t size);
} // namespace cluck

extern "C"
{
    // Private compiler/runtime entry points, not for native code.
    // Word entries for constructed operations. The owner is inst->enclosing.
    uint32_t CLU_RT_fields_compare(clu_slot *, cluck::Instance *, uint64_t, uint64_t);
    uint32_t CLU_RT_fields_copy(clu_slot *, cluck::Instance *, uint64_t);
    uint32_t CLU_RT_tagged_compare(clu_slot *, cluck::Instance *, uint64_t, uint64_t);
    uint32_t CLU_RT_tagged_copy(clu_slot *, cluck::Instance *, uint64_t);
    uint32_t CLU_RT_fields_get(clu_slot *, cluck::Instance *, uint64_t);
    uint32_t CLU_RT_fields_set(clu_slot *, cluck::Instance *, uint64_t, uint64_t);
    uint32_t CLU_RT_shallow_copy(clu_slot *, cluck::Instance *, uint64_t);
    uint32_t CLU_RT_fields_replace(clu_slot *, cluck::Instance *, uint64_t, uint64_t);
    uint32_t CLU_RT_tagged_change(clu_slot *, cluck::Instance *, uint64_t, uint64_t);
    uint32_t CLU_RT_tagged_make(clu_slot *, cluck::Instance *, uint64_t);
    uint32_t CLU_RT_tagged_is(clu_slot *, cluck::Instance *, uint64_t);
    uint32_t CLU_RT_tagged_value(clu_slot *, cluck::Instance *, uint64_t);

    uint32_t CLU_RT_record_constructor_new(clu_slot *out, int64_t field_count,
                                           uint8_t pointer_free);
    uint32_t CLU_RT_struct_constructor_new(clu_slot *out, int64_t field_count,
                                           uint8_t pointer_free);
}

#endif
