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
} // namespace cluck

#endif
