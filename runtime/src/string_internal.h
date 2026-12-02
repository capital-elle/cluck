#ifndef CLUCK_STRING_INTERNAL_H
#define CLUCK_STRING_INTERNAL_H

#include <cstddef>
#include <cstdint>

// The compiler emits string literals in this layout, so changing it means
// changing the compiler's string literal code generation too.
namespace cluck
{
struct RuntimeString
{
    int64_t size;
    // `size` bytes follow the header, with no terminator.
};

inline const uint8_t *string_bytes(const RuntimeString *string)
{
    return reinterpret_cast<const uint8_t *>(string + 1);
}

inline uint8_t *string_bytes(RuntimeString *string)
{
    return reinterpret_cast<uint8_t *>(string + 1);
}

// Returns nullptr if the string can't be allocated.
RuntimeString *alloc_string(size_t size);
RuntimeString *new_string(const uint8_t *bytes, size_t size);
} // namespace cluck

#endif
