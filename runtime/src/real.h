#ifndef CLUCK_REAL_H
#define CLUCK_REAL_H

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports.
    double CLU_RT_real_parse(const void *string);
    void *CLU_RT_real_unparse(double value);
}
#endif
