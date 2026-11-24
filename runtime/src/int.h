#ifndef CLUCK_INT_H
#define CLUCK_INT_H

#include "outcome.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports.
    uint32_t CLU_RT_int_parse(clu_slot *out, const void *string);
    uint32_t CLU_RT_int_unparse(clu_slot *out, int64_t value);
}
#endif
