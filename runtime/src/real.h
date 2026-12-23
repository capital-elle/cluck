#ifndef CLUCK_REAL_H
#define CLUCK_REAL_H

#include "outcome.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not for native code.
    uint32_t CLU_RT_real_parse(clu_slot *out, const void *string);
    uint32_t CLU_RT_real_unparse(clu_slot *out, double value);
    uint32_t CLU_RT_real_exponent(clu_slot *out, double value);
    uint32_t CLU_RT_real_mantissa(clu_slot *out, double value);
    uint32_t CLU_RT_e_form(clu_slot *out, double value, int64_t whole, int64_t fraction);
    uint32_t CLU_RT_f_form(clu_slot *out, double value, int64_t whole, int64_t fraction);
    uint32_t CLU_RT_g_form(clu_slot *out, double value, int64_t whole, int64_t fraction);
}
#endif
