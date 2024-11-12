#ifndef __ARRAY_H__
#define __ARRAY_H__

#include <cstdint>
#include <cstddef>

extern "C"
{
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