#ifndef CLUCK_SEQUENCE_H
#define CLUCK_SEQUENCE_H

#include "outcome.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not for native code.
    uint32_t CLU_RT_sequence_new(clu_slot *out, int64_t elem_size);
    uint32_t CLU_RT_sequence_constructor_addh(clu_slot *out, void *sequence, uint64_t element);
}

#endif
