#ifndef CLUCK_DATE_H
#define CLUCK_DATE_H

#include "outcome.h"

extern "C"
{
    uint32_t CLU_RT_now(clu_slot *out);
    uint32_t CLU_RT_now_utc(clu_slot *out);
    uint32_t CLU_RT_date_create(clu_slot *out, int64_t day, int64_t month, int64_t year,
                                int64_t hour, int64_t minute, int64_t second);
    uint32_t CLU_RT_date_create_with_tz(clu_slot *out, int64_t day, int64_t month, int64_t year,
                                        int64_t hour, int64_t minute, int64_t second,
                                        const void *zone);
    uint32_t CLU_RT_date_create_with_fold(clu_slot *out, int64_t day, int64_t month, int64_t year,
                                          int64_t hour, int64_t minute, int64_t second,
                                          const void *zone, int64_t fold);
    uint32_t CLU_RT_date_convert_to_tz(clu_slot *out, const void *date, const void *zone);
    uint32_t CLU_RT_date_get_all(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_all_with_tz(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_all_with_fold(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_is_ambiguous(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_fold(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_earlier(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_later(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_day(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_month(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_year(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_hour(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_minute(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_second(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_tz(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_get_utc_offset(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_unparse(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_unparse_date(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_unparse_time(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_copy(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_to_utc(clu_slot *out, const void *date);
    uint32_t CLU_RT_date_lt(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_date_le(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_date_gt(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_date_ge(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_date_equal(clu_slot *out, const void *a, const void *b);
    uint32_t CLU_RT_date_same_instant(clu_slot *out, const void *a, const void *b);
}
#endif
