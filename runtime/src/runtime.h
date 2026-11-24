#ifndef CLUCK_RUNTIME_H
#define CLUCK_RUNTIME_H

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports. The
    // compiler's main() calls CLU_RT_init once, before start_up, then one of
    // the others with start_up's outcome. It returns what they return.
    void CLU_RT_init(void);

    // start_up returned normally with exit status `status`.
    int32_t CLU_RT_finish(int32_t status);

    // start_up signalled failure with the string `message`.
    int32_t CLU_RT_uncaught_failure(const void *message);

    // A callee returned a status it can't signal, which is a compiler or
    // runtime bug.
    [[noreturn]] void CLU_RT_bad_status(uint32_t status);
}
#endif
