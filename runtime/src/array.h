#ifndef __ARRAY_H__
#define __ARRAY_H__

#include "outcome.h"

#include <cstddef>
#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not for native code.
    uint32_t CLU_RT_array_create(clu_slot *out, int64_t low, int64_t elem_size);
    uint32_t CLU_RT_array_new(clu_slot *out, int64_t elem_size);
    uint32_t CLU_RT_array_predict(clu_slot *out, int64_t low, int64_t size, int64_t elem_size);
    uint32_t CLU_RT_array_fill(clu_slot *out, int64_t low, int64_t size, uint64_t element,
                               int64_t elem_size);
    uint32_t CLU_RT_array_constructor_addh(clu_slot *out, void *array, uint64_t element);
    uint32_t CLU_RT_array_addh(clu_slot *out, void *array, uint64_t element);
    uint32_t CLU_RT_array_addl(clu_slot *out, void *array, uint64_t element);
    uint32_t CLU_RT_array_remh(clu_slot *out, void *array);
    uint32_t CLU_RT_array_reml(clu_slot *out, void *array);
    uint32_t CLU_RT_array_set_low(clu_slot *out, void *array, int64_t low);
    uint32_t CLU_RT_array_trim(clu_slot *out, void *array, int64_t low, int64_t size);
    uint32_t CLU_RT_array_copy1(clu_slot *out, const void *array);
    uint32_t CLU_RT_array_low(clu_slot *out, const void *array);
    uint32_t CLU_RT_array_high(clu_slot *out, const void *array);
    uint32_t CLU_RT_array_size(clu_slot *out, const void *array);
    uint32_t CLU_RT_array_empty(clu_slot *out, const void *array);
    uint32_t CLU_RT_array_fetch(clu_slot *out, void *array, int64_t index);
    uint32_t CLU_RT_array_store(clu_slot *out, void *array, int64_t index, uint64_t element);
    uint32_t CLU_RT_array_bottom(clu_slot *out, void *array);
    uint32_t CLU_RT_array_top(clu_slot *out, void *array);

    struct Array
    {
        void *data;
        size_t low_bound;
        size_t high_bound;
        size_t capacity;
    };

    /// Construct an array with the data stored in the heap.
    Array __Array_construct(size_t low_bound, void *data, size_t len, size_t item_size);
}
#endif
