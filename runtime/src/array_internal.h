#ifndef CLUCK_ARRAY_INTERNAL_H
#define CLUCK_ARRAY_INTERNAL_H

#include "outcome.h"

#include <cstddef>
#include <cstdint>

// Implementation detail shared with tests; never part of the public interface.
namespace cluck
{
// Generated code reads `low`, `size` and `elements` at these offsets. See
// src/codegen/inline_iterator.rs.
struct RuntimeArray
{
    int64_t low;
    int64_t size;
    size_t capacity;
    int64_t elem_size;
    void *elements;
};
static_assert(offsetof(RuntimeArray, low) == 0 && offsetof(RuntimeArray, size) == 8
              && offsetof(RuntimeArray, elements) == 32);

// High = low + size - 1 must be a legal int, even for an empty array.
inline bool high_bound_overflows(int64_t low, int64_t size)
{
    return size == 0 ? low == INT64_MIN : low > INT64_MAX - (size - 1);
}

// Element storage for `capacity` elements, from the garbage collector. The
// caller checks that the byte count can't overflow. Returns nullptr on failure.
void *new_elements(int64_t elem_size, size_t capacity);

// A new array with `size` elements, which the caller must all write. Signals
// failure, like array$fill, when Size or High wouldn't be a legal int, or when
// storage can't be allocated.
uint32_t new_array(clu_slot *out, int64_t low, uint64_t size, int64_t elem_size);

// Read or write the element at storage position `position`, which the caller
// has checked.
void read_element(clu_slot *out, const RuntimeArray *array, size_t position);
void write_element(RuntimeArray *array, size_t position, uint64_t element);
} // namespace cluck

#endif
