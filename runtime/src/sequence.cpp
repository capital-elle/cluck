#include "sequence.h"
#include "array.h"

// A sequence has an array's layout, with a low bound that is always 1. Only
// the constructor appends in place, while it holds the only reference to the
// new sequence; every other operation leaves a sequence unchanged.
extern "C" uint32_t CLU_RT_sequence_new(clu_slot *out, int64_t elem_size)
{
    return CLU_RT_array_new(out, elem_size);
}

extern "C" uint32_t CLU_RT_sequence_constructor_addh(clu_slot *out, void *sequence,
                                                    uint64_t element)
{
    return CLU_RT_array_constructor_addh(out, sequence, element);
}
