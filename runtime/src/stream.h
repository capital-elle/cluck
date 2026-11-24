#ifndef CLUCK_STREAM_H
#define CLUCK_STREAM_H

#include "outcome.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not CLU Native ABI exports.
    uint32_t CLU_RT_stream_primary_output(clu_slot *out);
    uint32_t CLU_RT_stream_puts(clu_slot *out, void *stream, const void *string);
    uint32_t CLU_RT_stream_putl(clu_slot *out, void *stream, const void *string);
}
#endif
