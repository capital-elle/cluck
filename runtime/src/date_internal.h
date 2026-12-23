#ifndef CLUCK_DATE_INTERNAL_H
#define CLUCK_DATE_INTERNAL_H

#include "outcome.h"
#include <ctime>

namespace cluck
{
struct RuntimeDate
{
    __int128 instant;
    int64_t year;
    int month, day, hour, minute, second, offset;
    int other_offset;    // Equal to offset unless this wall time occurs twice.
    RuntimeString *zone; // Interned by normalized zone name.
};

uint32_t local_date(clu_slot *out, std::time_t seconds);
bool file_time(const void *date, std::time_t &seconds);
} // namespace cluck
#endif
