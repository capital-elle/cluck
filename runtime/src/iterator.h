#ifndef CLUCK_ITERATOR_H
#define CLUCK_ITERATOR_H

#include "outcome.h"

extern "C"
{
    uint32_t CLU_RT_int_from_to(clu_slot *out, clu_body body, void *env, int64_t first,
                                int64_t last);
    uint32_t CLU_RT_int_from_to_by(clu_slot *out, clu_body body, void *env, int64_t first,
                                   int64_t last, int64_t step);
    uint32_t CLU_RT_string_chars(clu_slot *out, clu_body body, void *env, const void *string);
    uint32_t CLU_RT_array_elements(clu_slot *out, clu_body body, void *env, void *array);
    uint32_t CLU_RT_array_indexes(clu_slot *out, clu_body body, void *env, void *array);
    uint32_t CLU_RT_sequence_elements(clu_slot *out, clu_body body, void *env, void *sequence);
    uint32_t CLU_RT_sequence_indexes(clu_slot *out, clu_body body, void *env, void *sequence);
}

#endif
