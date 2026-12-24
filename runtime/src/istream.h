#ifndef CLUCK_ISTREAM_H
#define CLUCK_ISTREAM_H

#include "instance.h"

extern "C"
{
    uint32_t CLU_RT_istream_open(clu_slot *out, const void *name, const void *mode);
    uint32_t CLU_RT_istream_get_name(clu_slot *out, const void *stream);
    uint32_t CLU_RT_istream_empty(clu_slot *out, void *stream);
    uint32_t CLU_RT_istream_reset(clu_slot *out, void *stream);

    uint32_t CLU_RT_null_encode(clu_slot *, bool, void *);
    uint32_t CLU_RT_null_decode(clu_slot *, void *);
    uint32_t CLU_RT_bool_encode(clu_slot *, bool, void *);
    uint32_t CLU_RT_bool_decode(clu_slot *, void *);
    uint32_t CLU_RT_int_encode(clu_slot *, int64_t, void *);
    uint32_t CLU_RT_int_decode(clu_slot *, void *);
    uint32_t CLU_RT_real_encode(clu_slot *, double, void *);
    uint32_t CLU_RT_real_decode(clu_slot *, void *);
    uint32_t CLU_RT_char_encode(clu_slot *, uint8_t, void *);
    uint32_t CLU_RT_char_decode(clu_slot *, void *);
    uint32_t CLU_RT_string_encode(clu_slot *, const void *, void *);
    uint32_t CLU_RT_string_decode(clu_slot *, void *);
    uint32_t CLU_RT_file_name_encode(clu_slot *, const void *, void *);
    uint32_t CLU_RT_file_name_decode(clu_slot *, void *);
    uint32_t CLU_RT_date_encode(clu_slot *, const void *, void *);
    uint32_t CLU_RT_date_decode(clu_slot *, void *);
    uint32_t CLU_RT_unsupported_encode(clu_slot *, const void *, void *);
    uint32_t CLU_RT_unsupported_decode(clu_slot *, void *);

    uint32_t CLU_RT_image_encode(clu_slot *, cluck::Instance *, uint64_t, uint64_t);
    uint32_t CLU_RT_image_decode(clu_slot *, cluck::Instance *, uint64_t);
}

#endif
