#ifndef CLUCK_RUNTIME_H
#define CLUCK_RUNTIME_H

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not for native code. The
    // compiler's main() calls CLU_RT_init_v1 once, before start_up, then one of
    // the others with start_up's outcome. It returns what they return. The
    // version in CLU_RT_init_v1 is the compiler's ABI version, so a program
    // built for another one fails to link.
    void CLU_RT_init_v1(void);

    // start_up returned normally with exit status `status`.
    int32_t CLU_RT_finish(int32_t status);

    // start_up signalled failure with the string `message`.
    int32_t CLU_RT_uncaught_failure(const void *message);

    // A callee returned a status it can't signal, which is a compiler or
    // runtime bug.
    [[noreturn]] void CLU_RT_bad_status(uint32_t status);
}
#endif
