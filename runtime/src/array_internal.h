#ifndef CLUCK_ARRAY_INTERNAL_H
#define CLUCK_ARRAY_INTERNAL_H

#include <cstddef>
#include <cstdint>

// Implementation detail shared with tests; never part of the public interface.
namespace cluck
{
struct RuntimeArray
{
    int64_t low;
    int64_t size;
    size_t capacity;
    int64_t elem_size;
    void *elements;
};

// Element storage for `capacity` elements, from the garbage collector. The
// caller checks that the byte count can't overflow. Returns nullptr on failure.
void *new_elements(int64_t elem_size, size_t capacity);
} // namespace cluck

#endif
