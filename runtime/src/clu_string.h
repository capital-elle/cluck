#ifndef CLUCK_CLU_STRING_H
#define CLUCK_CLU_STRING_H

#include "outcome.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports.
    uint32_t CLU_RT_string_s2ac(clu_slot *out, const void *string);
    uint32_t CLU_RT_string_ac2s(clu_slot *out, const void *array);
}
#endif
