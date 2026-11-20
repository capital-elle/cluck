#include "clu_string.h"
#include "array.h"
#include "array_internal.h"
#include "string_internal.h"

#include <gc.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>

namespace
{
[[noreturn]] void string_failure(const char *message)
{
    std::fprintf(stderr, "CLU string runtime: %s\n", message);
    std::abort();
}
} // namespace

// A string's bytes are never pointers, so it is pointer-free to the collector.
cluck::RuntimeString *cluck::new_string(const uint8_t *bytes, size_t size)
{
    if (size > static_cast<uint64_t>(std::numeric_limits<int64_t>::max()) ||
        size > std::numeric_limits<size_t>::max() - sizeof(RuntimeString)) {
        string_failure("string size overflow");
    }
    auto *string = static_cast<RuntimeString *>(GC_MALLOC_ATOMIC(sizeof(RuntimeString) + size));
    if (string == nullptr) {
        string_failure("string allocation failed");
    }
    string->size = static_cast<int64_t>(size);
    if (size > 0) {
        std::memcpy(string_bytes(string), bytes, size);
    }
    return string;
}

extern "C" void *CLU_RT_string_s2ac(const void *handle)
{
    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    const auto size = static_cast<size_t>(string->size);
    auto *array = static_cast<cluck::RuntimeArray *>(CLU_RT_array_create(1, 1));
    if (size > 0) {
        array->elements = cluck::new_elements(1, size);
        if (array->elements == nullptr) {
            string_failure("s2ac element storage allocation failed");
        }
        std::memcpy(array->elements, cluck::string_bytes(string), size);
        array->size = string->size;
        array->capacity = size;
    }
    return array;
}

extern "C" void *CLU_RT_string_ac2s(const void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    if (array->elem_size != 1) {
        string_failure("ac2s needs an array of one-byte elements");
    }
    return cluck::new_string(static_cast<const uint8_t *>(array->elements),
                             static_cast<size_t>(array->size));
}
