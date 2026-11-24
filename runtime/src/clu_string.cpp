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
// A size too big to allocate is out of memory too.
cluck::RuntimeString *cluck::new_string(const uint8_t *bytes, size_t size)
{
    if (size > static_cast<uint64_t>(std::numeric_limits<int64_t>::max()) ||
        size > std::numeric_limits<size_t>::max() - sizeof(RuntimeString)) {
        return nullptr;
    }
    auto *string = static_cast<RuntimeString *>(GC_MALLOC_ATOMIC(sizeof(RuntimeString) + size));
    if (string == nullptr) {
        return nullptr;
    }
    string->size = static_cast<int64_t>(size);
    if (size > 0) {
        std::memcpy(string_bytes(string), bytes, size);
    }
    return string;
}

extern "C" uint32_t CLU_RT_string_s2ac(clu_slot *out, const void *handle)
{
    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    const auto size = static_cast<size_t>(string->size);
    const uint32_t created = CLU_RT_array_create(out, 1, 1);
    if (created != CLU_RT_NORMAL) {
        return created;
    }
    auto *array = static_cast<cluck::RuntimeArray *>(out[0].p);
    if (size > 0) {
        void *elements = cluck::new_elements(1, size);
        if (elements == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
        std::memcpy(elements, cluck::string_bytes(string), size);
        array->elements = elements;
        array->size = string->size;
        array->capacity = size;
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_ac2s(clu_slot *out, const void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    if (array->elem_size != 1) {
        string_failure("ac2s needs an array of one-byte elements");
    }
    auto *string = cluck::new_string(static_cast<const uint8_t *>(array->elements),
                                     static_cast<size_t>(array->size));
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = string;
    return CLU_RT_NORMAL;
}
