#ifndef CLUCK_CLU_STRING_H
#define CLUCK_CLU_STRING_H

#include "outcome.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not for native code.
    uint32_t CLU_RT_string_size(clu_slot *out, const void *string);
    uint32_t CLU_RT_string_empty(clu_slot *out, const void *string);
    uint32_t CLU_RT_string_fetch(clu_slot *out, const void *string, int64_t index);
    uint32_t CLU_RT_string_indexc(clu_slot *out, uint8_t c, const void *string);
    uint32_t CLU_RT_string_indexs(clu_slot *out, const void *pattern, const void *string);
    uint32_t CLU_RT_string_lt(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_string_le(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_string_ge(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_string_gt(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_string_equal(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_string_copy(clu_slot *out, const void *string);
    uint32_t CLU_RT_string_c2s(clu_slot *out, uint8_t c);
    uint32_t CLU_RT_string_concat(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_string_append(clu_slot *out, const void *string, uint8_t c);
    uint32_t CLU_RT_string_rest(clu_slot *out, const void *string, int64_t index);
    uint32_t CLU_RT_string_substr(clu_slot *out, const void *string, int64_t index, int64_t count);
    uint32_t CLU_RT_string_s2ac(clu_slot *out, const void *string);
    uint32_t CLU_RT_string_ac2s(clu_slot *out, const void *array);
    uint32_t CLU_RT_string_s2sc(clu_slot *out, const void *string);
    uint32_t CLU_RT_string_sc2s(clu_slot *out, const void *sequence);
}
#endif
