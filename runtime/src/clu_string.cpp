#include "clu_string.h"
#include "array.h"
#include "array_internal.h"
#include "string_internal.h"

#include <gc.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <string_view>

namespace
{
constexpr uint32_t fetch_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t rest_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t substr_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t substr_negative_size = CLU_RT_FIRST_SIGNAL + 1;

[[noreturn]] void string_failure(const char *message)
{
    std::fprintf(stderr, "CLU string runtime: %s\n", message);
    std::abort();
}

const cluck::RuntimeString *as_string(const void *handle)
{
    return static_cast<const cluck::RuntimeString *>(handle);
}

std::string_view as_view(const cluck::RuntimeString *string)
{
    return std::string_view(reinterpret_cast<const char *>(cluck::string_bytes(string)),
                            static_cast<size_t>(string->size));
}

int compare_strings(const cluck::RuntimeString *a, const cluck::RuntimeString *b)
{
    if (a == b) {
        return 0;
    }
    const auto a_size = static_cast<size_t>(a->size);
    const auto b_size = static_cast<size_t>(b->size);
    const size_t min_size = a_size < b_size ? a_size : b_size;
    if (min_size > 0) {
        const int cmp = std::memcmp(cluck::string_bytes(a), cluck::string_bytes(b), min_size);
        if (cmp != 0) {
            return cmp;
        }
    }
    if (a_size < b_size) {
        return -1;
    }
    if (a_size > b_size) {
        return 1;
    }
    return 0;
}
} // namespace

// A string's bytes are never pointers, so it is pointer-free to the collector.
// A size too big to allocate is out of memory too.
cluck::RuntimeString *cluck::alloc_string(size_t size)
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
    return string;
}

cluck::RuntimeString *cluck::new_string(const uint8_t *bytes, size_t size)
{
    auto *string = alloc_string(size);
    if (string == nullptr) {
        return nullptr;
    }
    if (size > 0) {
        std::memcpy(string_bytes(string), bytes, size);
    }
    return string;
}

extern "C" uint32_t CLU_RT_string_size(clu_slot *out, const void *handle)
{
    out[0].i = as_string(handle)->size;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_empty(clu_slot *out, const void *handle)
{
    out[0].b = static_cast<uint8_t>(as_string(handle)->size == 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_fetch(clu_slot *out, const void *handle, int64_t index)
{
    const auto *string = as_string(handle);
    if (index < 1 || index > string->size) {
        return fetch_bounds;
    }
    out[0].b = cluck::string_bytes(string)[static_cast<size_t>(index - 1)];
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_indexc(clu_slot *out, uint8_t c, const void *handle)
{
    const auto *string = as_string(handle);
    const auto size = static_cast<size_t>(string->size);
    if (size > 0) {
        const uint8_t *bytes = cluck::string_bytes(string);
        const void *found = std::memchr(bytes, c, size);
        if (found != nullptr) {
            out[0].i = static_cast<int64_t>(static_cast<const uint8_t *>(found) - bytes) + 1;
            return CLU_RT_NORMAL;
        }
    }
    out[0].i = 0;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_indexs(clu_slot *out, const void *pattern, const void *handle)
{
    const auto needle = as_view(as_string(pattern));
    const auto haystack = as_view(as_string(handle));
    const size_t pos = haystack.find(needle);
    out[0].i = pos == std::string_view::npos ? 0 : static_cast<int64_t>(pos) + 1;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_lt(clu_slot *out, const void *a, const void *b)
{
    out[0].b = static_cast<uint8_t>(compare_strings(as_string(a), as_string(b)) < 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_le(clu_slot *out, const void *a, const void *b)
{
    out[0].b = static_cast<uint8_t>(compare_strings(as_string(a), as_string(b)) <= 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_ge(clu_slot *out, const void *a, const void *b)
{
    out[0].b = static_cast<uint8_t>(compare_strings(as_string(a), as_string(b)) >= 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_gt(clu_slot *out, const void *a, const void *b)
{
    out[0].b = static_cast<uint8_t>(compare_strings(as_string(a), as_string(b)) > 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_equal(clu_slot *out, const void *a, const void *b)
{
    const auto *lhs = as_string(a);
    const auto *rhs = as_string(b);
    out[0].b = static_cast<uint8_t>(lhs->size == rhs->size && compare_strings(lhs, rhs) == 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_copy(clu_slot *out, const void *handle)
{
    out[0].p = const_cast<void *>(handle);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_c2s(clu_slot *out, uint8_t c)
{
    auto *string = cluck::new_string(&c, 1);
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = string;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_concat(clu_slot *out, const void *a, const void *b)
{
    const auto *lhs = as_string(a);
    const auto *rhs = as_string(b);
    const auto lhs_size = static_cast<size_t>(lhs->size);
    const auto rhs_size = static_cast<size_t>(rhs->size);
    if (lhs_size > std::numeric_limits<size_t>::max() - rhs_size) {
        return cluck::fail_out_of_memory(out);
    }
    auto *string = cluck::alloc_string(lhs_size + rhs_size);
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    uint8_t *dst = cluck::string_bytes(string);
    if (lhs_size > 0) {
        std::memcpy(dst, cluck::string_bytes(lhs), lhs_size);
    }
    if (rhs_size > 0) {
        std::memcpy(dst + lhs_size, cluck::string_bytes(rhs), rhs_size);
    }
    out[0].p = string;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_append(clu_slot *out, const void *handle, uint8_t c)
{
    const auto *src = as_string(handle);
    const auto src_size = static_cast<size_t>(src->size);
    if (src_size == std::numeric_limits<size_t>::max()) {
        return cluck::fail_out_of_memory(out);
    }
    auto *string = cluck::alloc_string(src_size + 1);
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    uint8_t *dst = cluck::string_bytes(string);
    if (src_size > 0) {
        std::memcpy(dst, cluck::string_bytes(src), src_size);
    }
    dst[src_size] = c;
    out[0].p = string;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_rest(clu_slot *out, const void *handle, int64_t index)
{
    const auto *src = as_string(handle);
    if (index < 1 || index - 1 > src->size) {
        return rest_bounds;
    }
    const auto offset = static_cast<size_t>(index - 1);
    const auto len = static_cast<size_t>(src->size) - offset;
    auto *string = cluck::new_string(cluck::string_bytes(src) + offset, len);
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = string;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_string_substr(clu_slot *out,
                                         const void *handle,
                                         int64_t index,
                                         int64_t count)
{
    const auto *src = as_string(handle);
    if (index < 1 || index - 1 > src->size) {
        return substr_bounds;
    }
    if (count < 0) {
        return substr_negative_size;
    }
    const auto offset = static_cast<uint64_t>(index - 1);
    const auto available = static_cast<uint64_t>(src->size) - offset;
    const auto requested = static_cast<uint64_t>(count);
    const auto len = static_cast<size_t>(requested < available ? requested : available);
    auto *string = cluck::new_string(cluck::string_bytes(src) + static_cast<size_t>(offset), len);
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = string;
    return CLU_RT_NORMAL;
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

// A sequence has an array's layout, with a low bound of 1, which is what s2ac makes.
extern "C" uint32_t CLU_RT_string_s2sc(clu_slot *out, const void *string)
{
    return CLU_RT_string_s2ac(out, string);
}

extern "C" uint32_t CLU_RT_string_sc2s(clu_slot *out, const void *sequence)
{
    return CLU_RT_string_ac2s(out, sequence);
}
