#ifndef CLUCK_CLU_STRING_H
#define CLUCK_CLU_STRING_H

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports.
    void *CLU_RT_string_s2ac(const void *string);
    void *CLU_RT_string_ac2s(const void *array);
}
#endif
