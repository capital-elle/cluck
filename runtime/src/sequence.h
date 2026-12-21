#ifndef CLUCK_SEQUENCE_H
#define CLUCK_SEQUENCE_H

#include "instance.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not for native code.
    uint32_t CLU_RT_collection_compare(clu_slot *, cluck::Instance *, uint64_t, uint64_t);
    uint32_t CLU_RT_collection_copy(clu_slot *, cluck::Instance *, uint64_t);
    uint32_t CLU_RT_array_fill_copy(clu_slot *, cluck::Instance *, uint64_t, uint64_t, uint64_t);
    uint32_t CLU_RT_sequence_fill_copy(clu_slot *, cluck::Instance *, uint64_t, uint64_t);
    uint32_t CLU_RT_sequence_new(clu_slot *out, int64_t elem_size);
    uint32_t CLU_RT_sequence_constructor_addh(clu_slot *out, void *sequence, uint64_t element);
    uint32_t CLU_RT_sequence_fill(clu_slot *out, int64_t size, uint64_t element,
                                  int64_t elem_size);
    uint32_t CLU_RT_sequence_e2s(clu_slot *out, uint64_t element, int64_t elem_size);
    uint32_t CLU_RT_sequence_size(clu_slot *out, const void *sequence);
    uint32_t CLU_RT_sequence_empty(clu_slot *out, const void *sequence);
    uint32_t CLU_RT_sequence_fetch(clu_slot *out, const void *sequence, int64_t index);
    uint32_t CLU_RT_sequence_bottom(clu_slot *out, const void *sequence);
    uint32_t CLU_RT_sequence_top(clu_slot *out, const void *sequence);
    uint32_t CLU_RT_sequence_replace(clu_slot *out, const void *sequence, int64_t index,
                                     uint64_t element);
    uint32_t CLU_RT_sequence_addh(clu_slot *out, const void *sequence, uint64_t element);
    uint32_t CLU_RT_sequence_addl(clu_slot *out, const void *sequence, uint64_t element);
    uint32_t CLU_RT_sequence_remh(clu_slot *out, const void *sequence);
    uint32_t CLU_RT_sequence_reml(clu_slot *out, const void *sequence);
    uint32_t CLU_RT_sequence_concat(clu_slot *out, const void *first, const void *second);
    uint32_t CLU_RT_sequence_subseq(clu_slot *out, const void *sequence, int64_t index,
                                    int64_t count);
    uint32_t CLU_RT_sequence_a2s(clu_slot *out, const void *array);
    uint32_t CLU_RT_sequence_s2a(clu_slot *out, const void *sequence);
}

#endif
