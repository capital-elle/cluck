#ifndef CLUCK_OUTCOME_H
#define CLUCK_OUTCOME_H

#include <clu/abi.h>

#include <cstdint>

// How a libcluck function behind a CLU operation reports its outcome, matching
// compiled CLU code and native procedures. It returns a status, and puts its
// results, or its signal's values, in the caller's buffer of 8-byte slots. The
// compiler's src/semantic/builtins.rs documents the convention.
static_assert(sizeof(clu_slot) == 8 && alignof(clu_slot) == 8);

// The routine returned normally, and its results are in the buffer.
inline constexpr uint32_t CLU_RT_NORMAL = CLU_NORMAL;
// The routine signalled failure, and slot 0 holds the message string.
inline constexpr uint32_t CLU_RT_FAILURE = CLU_FAILURE;
// The first status number for declared exceptions in name order.
inline constexpr uint32_t CLU_RT_FIRST_SIGNAL = CLU_FIRST_SIGNAL;
inline constexpr uint32_t CLU_RT_NEXT = CLU_NEXT;
inline constexpr uint32_t CLU_RT_STOP = CLU_STOP;

namespace cluck
{
struct RuntimeString;

// Signal failure with `message`.
inline uint32_t fail(clu_slot *out, RuntimeString *message)
{
    out[0].p = message;
    return CLU_RT_FAILURE;
}

// Signal failure("out of memory"). The message is built by CLU_RT_init_v2, so
// this allocates nothing and works even when the heap is full.
uint32_t fail_out_of_memory(clu_slot *out);

// Signal failure because an array's Low, High or Size would not be a legal
// int. Like fail_out_of_memory, these allocate nothing.
uint32_t fail_low_bound_overflow(clu_slot *out);
uint32_t fail_high_bound_overflow(clu_slot *out);
uint32_t fail_size_overflow(clu_slot *out);
uint32_t fail_unhandled_bounds(clu_slot *out);
} // namespace cluck

#endif
