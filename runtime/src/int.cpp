#include "int.h"
#include "string_internal.h"

#include <charconv>
#include <cstdio>
#include <cstdlib>
#include <limits>

namespace
{
[[noreturn]] void int_failure(const char *message)
{
    std::fprintf(stderr, "CLU int runtime: %s\n", message);
    std::abort();
}

bool is_digit(uint8_t byte)
{
    return byte >= '0' && byte <= '9';
}
} // namespace

// The whole argument is checked for bad_format before any digit can signal
// overflow, so a long malformed argument is reported as bad_format.
extern "C" uint32_t CLU_RT_int_parse(clu_slot *out, const void *handle)
{
    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    const uint8_t *bytes = cluck::string_bytes(string);
    const auto size = static_cast<size_t>(string->size);

    size_t start = 0;
    bool negative = false;
    if (size > 0 && (bytes[0] == '+' || bytes[0] == '-')) {
        negative = bytes[0] == '-';
        start = 1;
    }
    if (start == size) {
        int_failure("parse: bad_format");
    }
    for (size_t i = start; i < size; ++i) {
        if (!is_digit(bytes[i])) {
            int_failure("parse: bad_format");
        }
    }

    // The magnitude of the most negative int is one more than the largest int.
    const uint64_t limit = static_cast<uint64_t>(std::numeric_limits<int64_t>::max()) + negative;
    uint64_t magnitude = 0;
    for (size_t i = start; i < size; ++i) {
        const uint64_t digit = bytes[i] - '0';
        if (magnitude > (limit - digit) / 10) {
            int_failure("parse: overflow");
        }
        magnitude = magnitude * 10 + digit;
    }
    out[0].i = negative ? static_cast<int64_t>(0 - magnitude) : static_cast<int64_t>(magnitude);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_int_unparse(clu_slot *out, int64_t value)
{
    char buffer[std::numeric_limits<int64_t>::digits10 + 2];
    const auto result = std::to_chars(buffer, buffer + sizeof(buffer), value);
    auto *string = cluck::new_string(reinterpret_cast<const uint8_t *>(buffer),
                                     static_cast<size_t>(result.ptr - buffer));
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = string;
    return CLU_RT_NORMAL;
}
