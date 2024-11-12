/// Definition of the Array generator for CLU.  This includes both the cluster itself as well as supporting
// functions like constructors.

#include "array.h"

#include <gc/gc.h>

#include <cstring>

// Constructors for Arrays.  

Array __Array_construct(size_t low_bound, void *data, size_t len, size_t item_size)
{
    Array arr;
    if (len > 0) {
        arr.data = GC_malloc(len * item_size);
        std::memcpy(arr.data, data, len * item_size);
    } else {
        arr.data = nullptr;
    }
    arr.low_bound = low_bound;
    arr.high_bound = low_bound + len - 1;
    arr.capacity = len;
    return arr;
}
