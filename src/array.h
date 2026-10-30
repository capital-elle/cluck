#ifndef __ARRAY_H__
#define __ARRAY_H__

#include <cstddef>
#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports.
    void *CLU_RT_array_create(int64_t low, int64_t elem_size);
    void *CLU_RT_array_addh(void *array, uint64_t element);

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
