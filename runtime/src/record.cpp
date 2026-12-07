#include "record.h"

#include <gc.h>

#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>

namespace
{
[[noreturn]] void record_failure(const char *message)
{
    std::fprintf(stderr, "CLU record runtime: %s\n", message);
    std::abort();
}

// Allocate `field_count` zero-initialized 8-byte slots for a record or struct.
// Records and structs always have at least one field, so a non-positive count
// or an invalid boolean flag indicates a compiler bug and aborts.
uint32_t allocate_fields(clu_slot *out, int64_t field_count, uint8_t pointer_free)
{
    if (field_count <= 0) {
        record_failure("invalid field_count (expected >= 1)");
    }
    if (pointer_free != 0 && pointer_free != 1) {
        record_failure("invalid pointer_free flag (expected 0 or 1)");
    }
    constexpr uint64_t max_fields = std::numeric_limits<size_t>::max() / sizeof(clu_slot);
    if (static_cast<uint64_t>(field_count) > max_fields) {
        return cluck::fail_out_of_memory(out);
    }
    const size_t bytes = static_cast<size_t>(field_count) * sizeof(clu_slot);
    void *object = pointer_free != 0 ? GC_MALLOC_ATOMIC(bytes) : GC_MALLOC(bytes);
    if (object == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    if (pointer_free != 0) {
        // GC_MALLOC zeroes memory, while GC_MALLOC_ATOMIC does not; zeroing
        // keeps unused upper bytes of 1-byte fields deterministic.
        std::memset(object, 0, bytes);
    }
    out[0].p = object;
    return CLU_RT_NORMAL;
}
} // namespace

extern "C" uint32_t CLU_RT_record_constructor_new(clu_slot *out, int64_t field_count,
                                                  uint8_t pointer_free)
{
    return allocate_fields(out, field_count, pointer_free);
}

extern "C" uint32_t CLU_RT_struct_constructor_new(clu_slot *out, int64_t field_count,
                                                  uint8_t pointer_free)
{
    return allocate_fields(out, field_count, pointer_free);
}
