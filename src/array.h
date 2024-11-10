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

    Array __Array_u8_construct(size_t low_bound, void *data, size_t len);
    Array __Array_u64_construct(size_t low_bound, void *data, size_t len);
    Array __Array_usize_construct(size_t low_bound, void *data, size_t len);
}
#endif