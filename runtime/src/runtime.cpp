#include "runtime.h"

#include <gc.h>

// Some platforms, macOS among them, need the collector initialized from the
// main program before anything is allocated.
extern "C" void CLU_RT_init(void)
{
    GC_INIT();
}
