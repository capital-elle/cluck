/// Definition of the Array generator for CLU.  This includes both the cluster
/// itself as well as supporting
// functions like constructors.

#include "array.h"
#include "array_internal.h"

#include <gc.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <new>

namespace
{
[[noreturn]] void array_failure(const char *message)
{
    std::fprintf(stderr, "CLU array runtime: %s\n", message);
    std::abort();
}
} // namespace

// These plain C symbols are private compiler/runtime calls, not Native ABI v1
// exports. The compiler passes an explicit signed low bound (default 1), and
// element words contain opaque bits: eight bytes for ints, binary64 reals and
// pointers, or one low-order byte for bools, chars and nulls. Narrow by value
// so storage is independent of host endianness. Pointer words are never owned.
//
// The header is the mutable object's stable identity; only its separate storage
// moves during geometric growth. Both come from the garbage collector. The
// header and eight-byte element storage are scanned for pointers, because an
// element word may be a string or array; one-byte elements never are, so their
// storage is pointer-free. Even an empty array must have a representable high
// bound, low - 1. An allocation failure signals failure("out of memory"). Size,
// bound and byte-count failures abort with a diagnostic until the operations
// signal them; no exception may cross this C boundary.
extern "C" uint32_t CLU_RT_array_create(clu_slot *out, int64_t low, int64_t elem_size)
{
    if (elem_size != 1 && elem_size != 8) {
        array_failure("invalid elem_size (expected 1 or 8)");
    }
    if (low == std::numeric_limits<int64_t>::min()) {
        array_failure("high bound overflow");
    }
    void *header = GC_MALLOC(sizeof(cluck::RuntimeArray));
    if (header == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = new (header) cluck::RuntimeArray{low, 0, 0, elem_size, nullptr};
    return CLU_RT_NORMAL;
}

// A failed growth leaves the array unchanged.
extern "C" uint32_t CLU_RT_array_addh(clu_slot *out, void *handle, uint64_t element)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    const int64_t max_size = std::numeric_limits<int64_t>::max();
    if (array->size == max_size) {
        array_failure("size overflow");
    }
    // The appended element's index is low + the old size. Subtracting the
    // nonnegative size from INT64_MAX avoids overflowing the check itself.
    if (array->low > max_size - array->size) {
        array_failure("high bound overflow");
    }
    const uint64_t next_size = static_cast<uint64_t>(array->size) + 1;
    const size_t width = static_cast<size_t>(array->elem_size);
    const uint64_t byte_limit = std::numeric_limits<size_t>::max() / width;
    const size_t max_capacity =
        static_cast<size_t>(byte_limit < static_cast<uint64_t>(max_size) ? byte_limit : max_size);
    if (next_size > max_capacity) {
        array_failure("element storage size overflow");
    }
    if (next_size > array->capacity) {
        size_t capacity = array->capacity == 0 ? 1 : array->capacity;
        if (capacity < next_size) {
            capacity = capacity > max_capacity / 2 ? max_capacity : capacity * 2;
        }
        void *elements = array->elements == nullptr
                             ? cluck::new_elements(array->elem_size, capacity)
                             : GC_REALLOC(array->elements, capacity * width);
        if (elements == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
        array->elements = elements;
        array->capacity = capacity;
    }
    auto *destination = static_cast<uint8_t *>(array->elements) + array->size * width;
    if (width == 1) {
        *destination = static_cast<uint8_t>(element);
    } else {
        std::memcpy(destination, &element, sizeof(element));
    }
    ++array->size;
    out[0].p = handle;
    return CLU_RT_NORMAL;
}

void *cluck::new_elements(int64_t elem_size, size_t capacity)
{
    const size_t bytes = capacity * static_cast<size_t>(elem_size);
    return elem_size == 1 ? GC_MALLOC_ATOMIC(bytes) : GC_MALLOC(bytes);
}

// Constructors for Arrays.

Array __Array_construct(size_t low_bound, void *data, size_t len, size_t item_size)
{
    Array arr;
    if (len > 0) {
        if (item_size != 0 && len > std::numeric_limits<size_t>::max() / item_size) {
            array_failure("byte count overflow");
        }
        const size_t bytes = len * item_size;
        arr.data = item_size == 1 ? GC_MALLOC_ATOMIC(bytes) : GC_MALLOC(bytes);
        if (arr.data == nullptr) {
            array_failure("element storage allocation failed");
        }
        std::memcpy(arr.data, data, bytes);
    } else {
        arr.data = nullptr;
    }
    arr.low_bound = low_bound;
    arr.high_bound = low_bound + len - 1;
    arr.capacity = len;
    return arr;
}
