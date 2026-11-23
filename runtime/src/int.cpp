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
extern "C" int64_t CLU_RT_int_parse(const void *handle)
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
    return negative ? static_cast<int64_t>(0 - magnitude) : static_cast<int64_t>(magnitude);
}

extern "C" void *CLU_RT_int_unparse(int64_t value)
{
    char buffer[std::numeric_limits<int64_t>::digits10 + 2];
    const auto result = std::to_chars(buffer, buffer + sizeof(buffer), value);
    return cluck::new_string(reinterpret_cast<const uint8_t *>(buffer),
                             static_cast<size_t>(result.ptr - buffer));
}
