/// Definition of the Array generator for CLU.  This includes both the cluster itself as well as supporting
// functions like constructors.

#include "array.h"

#include <gc/gc.h>

#include <cstring>

// Constructors for Arrays.  We define 1 each for the 3 data sizes we need to support:
// 1 byte, 8 bytes, and the size of a pointer.  This code is repetitive, but it's also simple
// to call from llvm.

Array __Array_u8_construct(size_t low_bound, void *data, size_t len)
{
    Array arr;
    arr.data = GC_malloc(len * sizeof(uint8_t));
    std::memcpy(arr.data, data, len * sizeof(uint8_t));
    arr.low_bound = low_bound;
    arr.high_bound = low_bound + len - 1;
    arr.capacity = len;
    return arr;
}

Array __Array_u64_construct(size_t low_bound, void *data, size_t len)
{
    Array arr;
    arr.data = GC_malloc(len * sizeof(uint64_t));
    std::memcpy(arr.data, data, len * sizeof(uint64_t));
    arr.low_bound = low_bound;
    arr.high_bound = low_bound + len - 1;
    arr.capacity = len;
    return arr;
}

Array __Array_usize_construct(size_t low_bound, void *data, size_t len)
{
    Array arr;
    arr.data = GC_malloc(len * sizeof(size_t));
    std::memcpy(arr.data, data, len * sizeof(size_t));
    arr.low_bound = low_bound;
    arr.high_bound = low_bound + len - 1;
    arr.capacity = len;
    return arr;
}
