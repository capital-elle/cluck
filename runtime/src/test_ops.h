#ifndef CLUCK_TEST_OPS_H
#define CLUCK_TEST_OPS_H

#include "array.h"
#include "clu_string.h"
#include "int.h"
#include "outcome.h"
#include "real.h"
#include "stream.h"

#include <gtest/gtest.h>

#include <cstdint>
#include <stdexcept>

// The runtime's operations as plain functions that return their result, for
// tests that expect a normal return. Tests of failure call the CLU_RT_*
// functions directly.
namespace cluck::test
{
template <typename Call> clu_slot normal(Call call)
{
    clu_slot out[1] = {};
    const uint32_t status = call(out);
    if (status != CLU_RT_NORMAL) {
        ADD_FAILURE() << "expected CLU_RT_NORMAL (" << CLU_RT_NORMAL << "), got " << status;
        throw std::runtime_error("cluck::test::normal: unexpected status");
    }
    return out[0];
}

template <typename Call> bool normal_bool(Call call)
{
    const uint8_t value = normal(call).b;
    if (value != 0 && value != 1) {
        ADD_FAILURE() << "expected bool slot 0 or 1, got " << static_cast<int>(value);
    }
    return value != 0;
}

inline void *array_create(int64_t low, int64_t elem_size)
{
    return normal([&](clu_slot *out) { return CLU_RT_array_create(out, low, elem_size); }).p;
}

inline void *array_new(int64_t elem_size)
{
    return normal([&](clu_slot *out) { return CLU_RT_array_new(out, elem_size); }).p;
}

inline void *array_predict(int64_t low, int64_t size, int64_t elem_size)
{
    return normal([&](clu_slot *out) { return CLU_RT_array_predict(out, low, size, elem_size); }).p;
}

inline void *array_fill(int64_t low, int64_t size, uint64_t element, int64_t elem_size)
{
    return normal(
               [&](clu_slot *out) { return CLU_RT_array_fill(out, low, size, element, elem_size); })
        .p;
}

inline void *array_constructor_addh(void *array, uint64_t element)
{
    return normal([&](clu_slot *out) {
               return CLU_RT_array_constructor_addh(out, array, element);
           })
        .p;
}

inline void array_addh(void *array, uint64_t element)
{
    normal([&](clu_slot *out) { return CLU_RT_array_addh(out, array, element); });
}

inline void array_addl(void *array, uint64_t element)
{
    normal([&](clu_slot *out) { return CLU_RT_array_addl(out, array, element); });
}

inline clu_slot array_remh(void *array)
{
    return normal([&](clu_slot *out) { return CLU_RT_array_remh(out, array); });
}

inline clu_slot array_reml(void *array)
{
    return normal([&](clu_slot *out) { return CLU_RT_array_reml(out, array); });
}

inline void array_set_low(void *array, int64_t low)
{
    normal([&](clu_slot *out) { return CLU_RT_array_set_low(out, array, low); });
}

inline void array_trim(void *array, int64_t low, int64_t size)
{
    normal([&](clu_slot *out) { return CLU_RT_array_trim(out, array, low, size); });
}

inline clu_slot array_fetch(void *array, int64_t index)
{
    return normal([&](clu_slot *out) { return CLU_RT_array_fetch(out, array, index); });
}

inline void array_store(void *array, int64_t index, uint64_t element)
{
    normal([&](clu_slot *out) { return CLU_RT_array_store(out, array, index, element); });
}

inline clu_slot array_bottom(void *array)
{
    return normal([&](clu_slot *out) { return CLU_RT_array_bottom(out, array); });
}

inline clu_slot array_top(void *array)
{
    return normal([&](clu_slot *out) { return CLU_RT_array_top(out, array); });
}

inline int64_t int_parse(const void *string)
{
    return normal([&](clu_slot *out) { return CLU_RT_int_parse(out, string); }).i;
}

inline void *int_unparse(int64_t value)
{
    return normal([&](clu_slot *out) { return CLU_RT_int_unparse(out, value); }).p;
}

inline double real_parse(const void *string)
{
    return normal([&](clu_slot *out) { return CLU_RT_real_parse(out, string); }).r;
}

inline void *real_unparse(double value)
{
    return normal([&](clu_slot *out) { return CLU_RT_real_unparse(out, value); }).p;
}

inline int64_t real_exponent(double value)
{
    return normal([&](clu_slot *out) { return CLU_RT_real_exponent(out, value); }).i;
}

inline double real_mantissa(double value)
{
    return normal([&](clu_slot *out) { return CLU_RT_real_mantissa(out, value); }).r;
}

inline int64_t string_size(const void *string)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_size(out, string); }).i;
}

inline bool string_empty(const void *string)
{
    return normal_bool([&](clu_slot *out) { return CLU_RT_string_empty(out, string); });
}

inline uint8_t string_fetch(const void *string, int64_t index)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_fetch(out, string, index); }).b;
}

inline int64_t string_indexc(uint8_t c, const void *string)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_indexc(out, c, string); }).i;
}

inline int64_t string_indexs(const void *pattern, const void *string)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_indexs(out, pattern, string); }).i;
}

inline bool string_lt(const void *a, const void *b)
{
    return normal_bool([&](clu_slot *out) { return CLU_RT_string_lt(out, a, b); });
}

inline bool string_le(const void *a, const void *b)
{
    return normal_bool([&](clu_slot *out) { return CLU_RT_string_le(out, a, b); });
}

inline bool string_ge(const void *a, const void *b)
{
    return normal_bool([&](clu_slot *out) { return CLU_RT_string_ge(out, a, b); });
}

inline bool string_gt(const void *a, const void *b)
{
    return normal_bool([&](clu_slot *out) { return CLU_RT_string_gt(out, a, b); });
}

inline bool string_equal(const void *a, const void *b)
{
    return normal_bool([&](clu_slot *out) { return CLU_RT_string_equal(out, a, b); });
}

inline void *string_copy(const void *string)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_copy(out, string); }).p;
}

inline void *string_c2s(uint8_t c)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_c2s(out, c); }).p;
}

inline void *string_concat(const void *a, const void *b)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_concat(out, a, b); }).p;
}

inline void *string_append(const void *string, uint8_t c)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_append(out, string, c); }).p;
}

inline void *string_rest(const void *string, int64_t index)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_rest(out, string, index); }).p;
}

inline void *string_substr(const void *string, int64_t index, int64_t count)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_substr(out, string, index, count); }).p;
}

inline void *string_s2ac(const void *string)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_s2ac(out, string); }).p;
}

inline void *string_ac2s(const void *array)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_ac2s(out, array); }).p;
}

inline void *string_s2sc(const void *string)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_s2sc(out, string); }).p;
}

inline void *string_sc2s(const void *sequence)
{
    return normal([&](clu_slot *out) { return CLU_RT_string_sc2s(out, sequence); }).p;
}

inline void *stream_primary_output()
{
    return normal([&](clu_slot *out) { return CLU_RT_stream_primary_output(out); }).p;
}

inline void stream_puts(void *stream, const void *string)
{
    normal([&](clu_slot *out) { return CLU_RT_stream_puts(out, stream, string); });
}

inline void stream_putl(void *stream, const void *string)
{
    normal([&](clu_slot *out) { return CLU_RT_stream_putl(out, stream, string); });
}
} // namespace cluck::test

#endif
