#ifndef CLUCK_RUNTIME_H
#define CLUCK_RUNTIME_H

extern "C"
{
    // Private compiler/runtime entry point, not a CLU Native ABI export. The
    // compiler's main() calls it once, before start_up.
    void CLU_RT_init(void);
}
#endif
