#include "real.h"
#include "string_internal.h"

#include <gc.h>

#include <algorithm>
#include <charconv>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>

#include <locale.h>
#include <stdlib.h>
#if defined(__APPLE__)
#include <xlocale.h>
#endif

// Real is the finite IEEE 754 binary64 values with no subnormals, so Real_Min
// is DBL_MIN. A subnormal can't meet the manual's precision axiom (p >= 7).
// Every nonzero element of Real can be written in standard form with at most
// 17 mantissa digits (Max_width) and 3 exponent digits (Exp_width).
//
// Nothing here allocates with new, so no C++ exception can escape these
// extern "C" functions.
namespace
{
constexpr int max_width = 17;
constexpr int exp_width = 3;

constexpr uint32_t parse_bad_format = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t parse_overflow = CLU_RT_FIRST_SIGNAL + 1;
constexpr uint32_t parse_underflow = CLU_RT_FIRST_SIGNAL + 2;
constexpr uint32_t exponent_undefined = CLU_RT_FIRST_SIGNAL;

// The exponent is clamped to this. Clamping can't change which side of the
// double range a literal's order falls on, because the mantissa of a string
// in memory is far shorter than 2^61 digits.
constexpr int64_t exponent_limit = int64_t{1} << 61;

[[noreturn]] void real_failure(const char *message)
{
    std::fprintf(stderr, "CLU real runtime: %s\n", message);
    std::abort();
}

bool is_digit(uint8_t byte)
{
    return byte >= '0' && byte <= '9';
}

// A real or integer literal, without its optional sign.
struct Literal
{
    size_t mantissa_end;
    // The byte index of the first nonzero mantissa digit, or 0 when every
    // digit is zero.
    size_t first_nonzero;
    bool zero;
    // The power of ten of the first nonzero digit: the exponent in standard form.
    int64_t order;
};

bool split_literal(const uint8_t *bytes, size_t start, size_t size, Literal &literal)
{
    size_t i = start;
    size_t digits = 0;
    size_t period = 0;
    bool has_period = false;
    literal = Literal{start, 0, true, 0};
    for (; i < size; ++i) {
        if (bytes[i] == '.' && !has_period) {
            has_period = true;
            period = i;
        } else if (is_digit(bytes[i])) {
            if (bytes[i] != '0' && literal.zero) {
                literal.zero = false;
                literal.first_nonzero = i;
            }
            ++digits;
        } else {
            break;
        }
    }
    literal.mantissa_end = i;
    if (digits == 0) {
        return false;
    }
    if (!has_period) {
        period = i;
    }

    int64_t exponent = 0;
    if (i < size) {
        if (bytes[i] != 'e' && bytes[i] != 'E') {
            return false;
        }
        ++i;
        bool negative = false;
        if (i < size && (bytes[i] == '+' || bytes[i] == '-')) {
            negative = bytes[i] == '-';
            ++i;
        }
        if (i == size) {
            return false;
        }
        for (; i < size; ++i) {
            if (!is_digit(bytes[i])) {
                return false;
            }
            const int64_t digit = bytes[i] - '0';
            exponent =
                exponent > (exponent_limit - digit) / 10 ? exponent_limit : exponent * 10 + digit;
        }
        if (negative) {
            exponent = -exponent;
        }
    }

    if (!literal.zero) {
        const size_t first = literal.first_nonzero;
        const auto shift = first < period ? static_cast<int64_t>(period - first) - 1
                                          : -static_cast<int64_t>(first - period);
        literal.order = shift + exponent;
    }
    return true;
}

const char *find_exponent_mark(const char *first, const char *last)
{
    return static_cast<const char *>(std::memchr(first, 'e', static_cast<size_t>(last - first)));
}

// The exact decimal value of a double: its significant digits, with no
// trailing zeros, and the power of ten of the first one.
struct ExactDecimal
{
    char digits[1100];
    size_t count;
    int64_t order;
};

ExactDecimal exact_decimal(double value)
{
    // Every binary64 value has an exact decimal expansion of at most 767
    // significant digits, so this precision prints it exactly.
    char scientific[1200];
    const auto result = std::to_chars(scientific, scientific + sizeof(scientific), value,
                                      std::chars_format::scientific, 1080);
    const char *mark = find_exponent_mark(scientific, result.ptr);
    ExactDecimal exact{};
    exact.digits[0] = scientific[0];
    exact.count = 1;
    for (const char *digit = scientific + 2; digit < mark; ++digit) {
        exact.digits[exact.count++] = *digit;
    }
    while (exact.count > 1 && exact.digits[exact.count - 1] == '0') {
        --exact.count;
    }
    const char *exponent = mark[1] == '+' ? mark + 2 : mark + 1;
    int order = 0;
    std::from_chars(exponent, result.ptr, order);
    exact.order = order;
    return exact;
}

// Compare a nonzero literal's exact value with a positive bound's.
int compare(const uint8_t *bytes, const Literal &literal, const ExactDecimal &bound)
{
    if (literal.order != bound.order) {
        return literal.order < bound.order ? -1 : 1;
    }
    size_t next = 0;
    for (size_t i = literal.first_nonzero; i < literal.mantissa_end; ++i) {
        if (bytes[i] == '.') {
            continue;
        }
        if (next == bound.count) {
            if (bytes[i] != '0') {
                return 1;
            }
            continue;
        }
        if (bytes[i] != bound.digits[next]) {
            return bytes[i] < bound.digits[next] ? -1 : 1;
        }
        ++next;
    }
    return next < bound.count ? -1 : 0;
}

// Created on first use. CLU programs are single threaded, so this needs no
// thread-safe initialization.
locale_t c_locale = locale_t{};

// strtod_l is used instead of std::from_chars, which libc++ only has from
// version 20. The "C" locale makes the period the decimal point whatever the
// program's locale is. The C locale always exists, so newlocale can only fail
// for lack of memory. A failure isn't kept, so a later call tries again.
locale_t get_c_locale()
{
    if (c_locale == locale_t{}) {
        c_locale = newlocale(LC_ALL_MASK, "C", locale_t{});
    }
    return c_locale;
}

enum class Form
{
    Exponential,
    Fixed,
    General
};

constexpr uint32_t illegal_field_width = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t insufficient_field_width = CLU_RT_FIRST_SIGNAL + 1;

// Follow PCLU for exact ties, rounding away from zero. Working on the stored
// value's exact digits also makes rounding independent of the floating-point mode.
void round_digits(ExactDecimal &decimal, int64_t keep)
{
    if (keep >= static_cast<int64_t>(decimal.count)) {
        return;
    }
    if (keep < 0) {
        decimal = {};
        return;
    }
    const auto n = static_cast<size_t>(keep);
    const bool up = decimal.digits[n] >= '5';
    decimal.count = n;
    if (up) {
        while (decimal.count && decimal.digits[decimal.count - 1] == '9') {
            --decimal.count;
        }
        if (decimal.count) {
            ++decimal.digits[decimal.count - 1];
        } else {
            decimal.digits[0] = '1';
            decimal.count = 1;
            ++decimal.order;
        }
    }
}

// A very wide integer field can shift even a normal real past three exponent
// digits. Keep the full exponent in that case so the literal retains its value.
size_t write_exponent(char *end, int64_t order, int64_t whole)
{
    const int64_t point = order + 1;
    uint64_t magnitude = point < 0 ? static_cast<uint64_t>(whole) + (-point)
                                   : static_cast<uint64_t>(std::abs(point - whole));
    char *p = end;
    do {
        *--p = static_cast<char>('0' + magnitude % 10);
        magnitude /= 10;
    } while (magnitude != 0 || end - p < exp_width);
    *--p = point < whole ? '-' : '+';
    *--p = 'e';
    return static_cast<size_t>(end - p);
}

uint32_t write_form(clu_slot *out, const ExactDecimal &decimal, bool negative, int64_t whole,
                    int64_t fraction, bool exponential)
{
    char exponent[32];
    char *end = exponent + sizeof(exponent);
    const bool zero = decimal.count == 0 || decimal.digits[0] == '0';
    const size_t suffix = exponential ? write_exponent(end, decimal.order, zero ? 1 : whole) : 0;
    const bool point = !exponential || fraction != 0;
    const auto length = static_cast<uint64_t>(whole) + fraction + point;
    const auto size = length + negative + suffix;
    if (size > std::numeric_limits<size_t>::max()) {
        return cluck::fail_out_of_memory(out);
    }
    auto *string = cluck::alloc_string(static_cast<size_t>(size));
    if (string == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    auto *bytes = cluck::string_bytes(string);
    if (negative) {
        *bytes++ = '-';
    }
    std::memset(bytes, '0', length);
    if (point) {
        bytes[whole] = '.';
    }
    if (!zero) {
        const auto start = exponential ? 0 : whole - (decimal.order + 1);
        for (size_t i = 0; i < decimal.count; ++i) {
            const size_t pos = start + i;
            bytes[pos < static_cast<size_t>(whole) ? pos : pos + 1] = decimal.digits[i];
        }
    }
    std::memcpy(bytes + length, end - suffix, suffix);
    out[0].p = string;
    return CLU_RT_NORMAL;
}

uint32_t format_real(clu_slot *out, Form form, double value, int64_t whole, int64_t fraction)
{
    if (whole < 0 || fraction < 0 || (whole == 0 && fraction == 0)) {
        return illegal_field_width;
    }
    if (!std::isfinite(value)) {
        real_failure("format: no literal for an infinity or NaN");
    }

    auto decimal = exact_decimal(std::fabs(value));
    const bool use_fixed = value == 0 || (-1 <= decimal.order && decimal.order < whole);
    if (form == Form::Fixed || (form == Form::General && use_fixed)) {
        auto rounded = decimal;
        const int64_t point = decimal.order + 1;
        if (fraction < static_cast<int64_t>(decimal.count) - point) {
            round_digits(rounded, point + fraction);
        }
        const bool zero = rounded.count == 0 || value == 0;
        if (zero || rounded.order < whole) {
            const int64_t width = whole == 0 ? 0 : std::max<int64_t>(1, rounded.order + 1);
            return write_form(out, rounded, value < 0, width, fraction, false);
        }
        if (form == Form::Fixed) {
            return insufficient_field_width;
        }
    }

    // A carry can push g_form out of fixed notation. Round the original digits only once.
    if (whole > INT64_MAX - fraction) {
        return cluck::fail_out_of_memory(out);
    }
    if (form == Form::General) {
        if (whole + fraction < exp_width + 3) {
            return insufficient_field_width;
        }
        fraction = whole + fraction - exp_width - 3;
        whole = 1;
    }
    round_digits(decimal, whole + fraction);
    return write_form(out, decimal, value < 0, whole, fraction, true);
}
} // namespace

extern "C" uint32_t CLU_RT_real_parse(clu_slot *out, const void *handle)
{
    static const ExactDecimal real_max = exact_decimal(std::numeric_limits<double>::max());
    static const ExactDecimal real_min = exact_decimal(std::numeric_limits<double>::min());

    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    const uint8_t *bytes = cluck::string_bytes(string);
    const auto size = static_cast<size_t>(string->size);

    size_t start = 0;
    bool negative = false;
    if (size > 0 && (bytes[0] == '+' || bytes[0] == '-')) {
        negative = bytes[0] == '-';
        start = 1;
    }
    Literal literal;
    if (!split_literal(bytes, start, size, literal)) {
        return parse_bad_format;
    }
    if (literal.zero) {
        out[0].r = negative ? -0.0 : 0.0;
        return CLU_RT_NORMAL;
    }
    // The manual defines both signals by the literal's exact value, before it
    // is rounded to a double.
    if (compare(bytes, literal, real_max) > 0) {
        return parse_overflow;
    }
    if (compare(bytes, literal, real_min) < 0) {
        return parse_underflow;
    }

    // strtod_l accepts more forms than a CLU literal, but split_literal has
    // already rejected those, and the value is known to be in range.
    const locale_t locale = get_c_locale();
    if (locale == locale_t{}) {
        return cluck::fail_out_of_memory(out);
    }
    // strtod_l needs a terminated copy. Its bytes hold no pointers, so it is
    // pointer-free to the collector.
    const size_t length = size - start;
    auto *text = static_cast<char *>(GC_MALLOC_ATOMIC(length + 1));
    if (text == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    std::memcpy(text, bytes + start, length);
    text[length] = '\0';
    char *end = nullptr;
    const double magnitude = strtod_l(text, &end, locale);
    if (end != text + length) {
        real_failure("parse: conversion failed");
    }
    out[0].r = negative ? -magnitude : magnitude;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_real_unparse(clu_slot *out, double value)
{
    if (!std::isfinite(value)) {
        real_failure("unparse: no literal for an infinity or NaN");
    }
    // The longest literal is a sign, 17 digits, a period, "e-" and 3 exponent digits.
    char literal[32];
    size_t length = 0;
    // CLU's reals have one zero, so IEEE negative zero is written as "0.".
    if (value < 0) {
        literal[length++] = '-';
    }
    const double magnitude = std::fabs(value);
    auto finish = [&] {
        auto *string = cluck::new_string(reinterpret_cast<const uint8_t *>(literal), length);
        if (string == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
        out[0].p = string;
        return CLU_RT_NORMAL;
    };

    // An integral value in the int range is written with no fraction or exponent.
    if (magnitude == std::trunc(magnitude) &&
        (magnitude < 0x1p63 || (magnitude == 0x1p63 && value < 0))) {
        const auto result = std::to_chars(literal + length, literal + sizeof(literal),
                                          static_cast<uint64_t>(magnitude));
        length = static_cast<size_t>(result.ptr - literal);
        literal[length++] = '.';
        return finish();
    }

    // The shortest digits that read back as the same value, such as "1.25e+02".
    char scientific[32];
    const auto result = std::to_chars(scientific, scientific + sizeof(scientific), magnitude,
                                      std::chars_format::scientific);
    const char *mark = find_exponent_mark(scientific, result.ptr);
    char digits[max_width];
    int digit_count = 0;
    digits[digit_count++] = scientific[0];
    for (const char *digit = scientific + 2; digit < mark; ++digit) {
        digits[digit_count++] = *digit;
    }
    int exponent = 0;
    std::from_chars(mark[1] == '+' ? mark + 2 : mark + 1, result.ptr, exponent);

    auto put_digits = [&](int from, int to) {
        std::memcpy(literal + length, digits + from, static_cast<size_t>(to - from));
        length += static_cast<size_t>(to - from);
    };
    if (-1 <= exponent && exponent < max_width) {
        // The value isn't integral, so at least one digit follows the integer
        // part. Leading zeros of the integer part are dropped, so .5 has none.
        put_digits(0, exponent + 1);
        literal[length++] = '.';
        put_digits(exponent + 1, digit_count);
    } else {
        put_digits(0, 1);
        literal[length++] = '.';
        put_digits(1, digit_count);
        literal[length++] = 'e';
        if (exponent < 0) {
            literal[length++] = '-';
        }
        int place = 1;
        for (int i = 1; i < exp_width; ++i) {
            place *= 10;
        }
        for (const int magnitude_of_exponent = std::abs(exponent); place > 0; place /= 10) {
            literal[length++] = static_cast<char>('0' + magnitude_of_exponent / place % 10);
        }
    }
    return finish();
}

extern "C" uint32_t CLU_RT_real_exponent(clu_slot *out, double value)
{
    if (value == 0.0) {
        return exponent_undefined;
    }
    if (!std::isfinite(value)) {
        real_failure("exponent: no exponent for an infinity or NaN");
    }
    out[0].i = exact_decimal(std::fabs(value)).order;
    return CLU_RT_NORMAL;
}

// The manual defines the mantissa as Approx(value / 10^exponent(value)). The
// exact decimal digits are that quotient, so reading them back rounds once.
extern "C" uint32_t CLU_RT_real_mantissa(clu_slot *out, double value)
{
    if (value == 0.0) {
        out[0].r = 0.0;
        return CLU_RT_NORMAL;
    }
    if (!std::isfinite(value)) {
        real_failure("mantissa: no mantissa for an infinity or NaN");
    }
    const locale_t locale = get_c_locale();
    if (locale == locale_t{}) {
        return cluck::fail_out_of_memory(out);
    }
    const ExactDecimal exact = exact_decimal(std::fabs(value));
    // The first digit, a period, the other digits and a terminator.
    char text[sizeof(exact.digits) + 2];
    size_t length = 0;
    text[length++] = exact.digits[0];
    text[length++] = '.';
    std::memcpy(text + length, exact.digits + 1, exact.count - 1);
    length += exact.count - 1;
    text[length] = '\0';
    char *end = nullptr;
    const double magnitude = strtod_l(text, &end, locale);
    if (end != text + length) {
        real_failure("mantissa: conversion failed");
    }
    out[0].r = std::signbit(value) ? -magnitude : magnitude;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_e_form(clu_slot *out, double value, int64_t whole, int64_t fraction)
{
    return format_real(out, Form::Exponential, value, whole, fraction);
}

extern "C" uint32_t CLU_RT_f_form(clu_slot *out, double value, int64_t whole, int64_t fraction)
{
    return format_real(out, Form::Fixed, value, whole, fraction);
}

extern "C" uint32_t CLU_RT_g_form(clu_slot *out, double value, int64_t whole, int64_t fraction)
{
    return format_real(out, Form::General, value, whole, fraction);
}
