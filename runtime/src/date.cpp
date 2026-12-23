#include "date.h"
#include "date_internal.h"
#include "string_internal.h"

#include <gc.h>

#include <cstdio>
#include <limits>
#include <utility>

namespace
{
const cluck::RuntimeDate &date(const void *handle)
{
    return *static_cast<const cluck::RuntimeDate *>(handle);
}

bool equal(const cluck::RuntimeDate &a, const cluck::RuntimeDate &b)
{
    return a.instant == b.instant && a.offset == b.offset && a.zone == b.zone;
}

// Of two identical wall times, the smaller offset gives the later instant.
bool later(const cluck::RuntimeDate &d)
{
    return d.offset < d.other_offset;
}

uint32_t occurrence(clu_slot *out, const void *handle, bool want_later)
{
    const auto &d = date(handle);
    if (d.offset == d.other_offset || later(d) == want_later) {
        return CLU_RT_date_copy(out, handle);
    }
    auto *other = static_cast<cluck::RuntimeDate *>(GC_MALLOC(sizeof(cluck::RuntimeDate)));
    if (!other) {
        return cluck::fail_out_of_memory(out);
    }
    *other = d;
    other->instant += static_cast<int64_t>(d.offset) - d.other_offset;
    std::swap(other->offset, other->other_offset);
    out[0].p = other;
    return CLU_RT_NORMAL;
}

uint32_t format(clu_slot *out, const cluck::RuntimeDate &d, bool calendar, bool clock)
{
    static constexpr const char *months[] = {"January",   "February", "March",    "April",
                                             "May",       "June",     "July",     "August",
                                             "September", "October",  "November", "December"};
    char text[64];
    size_t n = 0;
    if (calendar) {
        n = std::snprintf(text, sizeof(text), "%d %s %lld", d.day, months[d.month - 1],
                          static_cast<long long>(d.year));
    }
    if (clock) {
        if (calendar) {
            text[n++] = ' ';
        }
        n +=
            std::snprintf(text + n, sizeof(text) - n, "%02d:%02d:%02d", d.hour, d.minute, d.second);
    }
    auto *result = cluck::new_string(reinterpret_cast<const uint8_t *>(text), n);
    if (!result) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = result;
    return CLU_RT_NORMAL;
}
} // namespace

bool cluck::file_time(const void *handle, std::time_t &seconds)
{
    const auto value = date(handle).instant;
    if (value < std::numeric_limits<std::time_t>::min() ||
        value > std::numeric_limits<std::time_t>::max()) {
        return false;
    }
    seconds = static_cast<std::time_t>(value);
    return true;
}

extern "C" uint32_t CLU_RT_date_get_all(clu_slot *out, const void *handle)
{
    const auto &d = date(handle);
    out[0].i = d.day;
    out[1].i = d.month;
    out[2].i = d.year;
    out[3].i = d.hour;
    out[4].i = d.minute;
    out[5].i = d.second;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_all_with_tz(clu_slot *out, const void *handle)
{
    CLU_RT_date_get_all(out, handle);
    out[6].p = date(handle).zone;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_all_with_fold(clu_slot *out, const void *handle)
{
    CLU_RT_date_get_all_with_tz(out, handle);
    out[7].i = later(date(handle));
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_is_ambiguous(clu_slot *out, const void *handle)
{
    const auto &d = date(handle);
    out[0].b = d.offset != d.other_offset;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_fold(clu_slot *out, const void *handle)
{
    out[0].i = later(date(handle));
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_earlier(clu_slot *out, const void *handle)
{
    return occurrence(out, handle, false);
}

extern "C" uint32_t CLU_RT_date_later(clu_slot *out, const void *handle)
{
    return occurrence(out, handle, true);
}

extern "C" uint32_t CLU_RT_date_get_day(clu_slot *out, const void *handle)
{
    out[0].i = date(handle).day;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_month(clu_slot *out, const void *handle)
{
    out[0].i = date(handle).month;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_year(clu_slot *out, const void *handle)
{
    out[0].i = date(handle).year;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_hour(clu_slot *out, const void *handle)
{
    out[0].i = date(handle).hour;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_minute(clu_slot *out, const void *handle)
{
    out[0].i = date(handle).minute;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_second(clu_slot *out, const void *handle)
{
    out[0].i = date(handle).second;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_tz(clu_slot *out, const void *handle)
{
    out[0].p = date(handle).zone;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_get_utc_offset(clu_slot *out, const void *handle)
{
    out[0].i = date(handle).offset;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_copy(clu_slot *out, const void *handle)
{
    out[0].p = const_cast<void *>(handle);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_unparse(clu_slot *out, const void *handle)
{
    return format(out, date(handle), true, true);
}

extern "C" uint32_t CLU_RT_date_unparse_date(clu_slot *out, const void *handle)
{
    return format(out, date(handle), true, false);
}

extern "C" uint32_t CLU_RT_date_unparse_time(clu_slot *out, const void *handle)
{
    return format(out, date(handle), false, true);
}

extern "C" uint32_t CLU_RT_date_equal(clu_slot *out, const void *a, const void *b)
{
    out[0].b = equal(date(a), date(b));
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_same_instant(clu_slot *out, const void *a, const void *b)
{
    out[0].b = date(a).instant == date(b).instant;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_lt(clu_slot *out, const void *a, const void *b)
{
    out[0].b = date(a).instant < date(b).instant;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_le(clu_slot *out, const void *a, const void *b)
{
    out[0].b = date(a).instant < date(b).instant || equal(date(a), date(b));
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_gt(clu_slot *out, const void *a, const void *b)
{
    out[0].b = date(a).instant > date(b).instant;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_date_ge(clu_slot *out, const void *a, const void *b)
{
    out[0].b = date(a).instant > date(b).instant || equal(date(a), date(b));
    return CLU_RT_NORMAL;
}
