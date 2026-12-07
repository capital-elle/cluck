#ifndef CLUCK_RECORD_H
#define CLUCK_RECORD_H

#include "outcome.h"

#include <cstdint>

extern "C"
{
    // Private compiler/runtime entry points, not for native code.
    uint32_t CLU_RT_record_constructor_new(clu_slot *out, int64_t field_count,
                                           uint8_t pointer_free);
    uint32_t CLU_RT_struct_constructor_new(clu_slot *out, int64_t field_count,
                                           uint8_t pointer_free);
}

#endif
