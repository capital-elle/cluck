#ifndef CLUCK_TEST_STRINGS_H
#define CLUCK_TEST_STRINGS_H

#include "string_internal.h"

#include <string>

// Conversions between std::string and runtime strings, for tests only.
namespace cluck::test
{
inline RuntimeString *make(const std::string &text)
{
    return new_string(reinterpret_cast<const uint8_t *>(text.data()), text.size());
}

inline std::string text_of(const void *handle)
{
    const auto *string = static_cast<const RuntimeString *>(handle);
    return std::string(reinterpret_cast<const char *>(string_bytes(string)),
                       static_cast<size_t>(string->size));
}
} // namespace cluck::test

#endif
