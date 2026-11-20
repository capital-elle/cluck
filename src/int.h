#ifndef CLUCK_INT_H
#define CLUCK_INT_H

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports.
    int64_t CLU_RT_int_parse(const void *string);
    void *CLU_RT_int_unparse(int64_t value);
}
#endif
