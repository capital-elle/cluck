#include "sequence.h"
#include "array.h"
#include "array_internal.h"

#include <cstring>

// A sequence has an array's layout, with a low bound that is always 1. Only
// the constructor appends in place, while it holds the only reference to the
// new sequence; every other operation leaves a sequence unchanged.
namespace
{
using cluck::RuntimeArray;

constexpr uint32_t fill_negative_size = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t fetch_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t bottom_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t top_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t replace_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t remh_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t reml_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t subseq_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t subseq_negative_size = CLU_RT_FIRST_SIGNAL + 1;

const RuntimeArray *as_sequence(const void *handle)
{
    return static_cast<const RuntimeArray *>(handle);
}

// A new sequence of `size` elements, which the caller writes. s2a's array also
// has low bound 1, so it is made the same way.
uint32_t new_sequence(clu_slot *out, uint64_t size, int64_t elem_size)
{
    return cluck::new_array(out, 1, size, elem_size);
}

RuntimeArray *result_of(clu_slot *out)
{
    return static_cast<RuntimeArray *>(out[0].p);
}

void copy_elements(RuntimeArray *to, size_t to_position, const RuntimeArray *from,
                   size_t from_position, size_t count)
{
    if (count == 0) {
        return;
    }
    const auto width = static_cast<size_t>(from->elem_size);
    std::memcpy(static_cast<uint8_t *>(to->elements) + to_position * width,
                static_cast<const uint8_t *>(from->elements) + from_position * width,
                count * width);
}

size_t size_of(const RuntimeArray *sequence)
{
    return static_cast<size_t>(sequence->size);
}

// A sequence of `source`'s elements from `position`, with `count` of them.
uint32_t copy_of(clu_slot *out, const RuntimeArray *source, size_t position, size_t count)
{
    const uint32_t created = new_sequence(out, count, source->elem_size);
    if (created == CLU_RT_NORMAL) {
        copy_elements(result_of(out), 0, source, position, count);
    }
    return created;
}

// Where the element with index `index` is in storage, or false unless
// 1 <= index <= Size.
bool position_of(const RuntimeArray *sequence, int64_t index, size_t *position)
{
    if (index < 1 || index > sequence->size) {
        return false;
    }
    *position = static_cast<size_t>(index - 1);
    return true;
}
} // namespace

extern "C" uint32_t CLU_RT_sequence_new(clu_slot *out, int64_t elem_size)
{
    return CLU_RT_array_new(out, elem_size);
}

extern "C" uint32_t CLU_RT_sequence_constructor_addh(clu_slot *out, void *sequence,
                                                    uint64_t element)
{
    return CLU_RT_array_constructor_addh(out, sequence, element);
}

extern "C" uint32_t CLU_RT_sequence_fill(clu_slot *out, int64_t size, uint64_t element,
                                         int64_t elem_size)
{
    if (size < 0) {
        return fill_negative_size;
    }
    return CLU_RT_array_fill(out, 1, size, element, elem_size);
}

extern "C" uint32_t CLU_RT_sequence_e2s(clu_slot *out, uint64_t element, int64_t elem_size)
{
    const uint32_t created = new_sequence(out, 1, elem_size);
    if (created == CLU_RT_NORMAL) {
        cluck::write_element(result_of(out), 0, element);
    }
    return created;
}

extern "C" uint32_t CLU_RT_sequence_size(clu_slot *out, const void *sequence)
{
    out[0].i = as_sequence(sequence)->size;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_sequence_empty(clu_slot *out, const void *sequence)
{
    out[0].b = as_sequence(sequence)->size == 0 ? 1 : 0;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_sequence_fetch(clu_slot *out, const void *handle, int64_t index)
{
    const RuntimeArray *sequence = as_sequence(handle);
    size_t position;
    if (!position_of(sequence, index, &position)) {
        return fetch_bounds;
    }
    cluck::read_element(out, sequence, position);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_sequence_bottom(clu_slot *out, const void *handle)
{
    const RuntimeArray *sequence = as_sequence(handle);
    if (sequence->size == 0) {
        return bottom_bounds;
    }
    cluck::read_element(out, sequence, 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_sequence_top(clu_slot *out, const void *handle)
{
    const RuntimeArray *sequence = as_sequence(handle);
    if (sequence->size == 0) {
        return top_bounds;
    }
    cluck::read_element(out, sequence, size_of(sequence) - 1);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_sequence_replace(clu_slot *out, const void *handle, int64_t index,
                                            uint64_t element)
{
    const RuntimeArray *sequence = as_sequence(handle);
    size_t position;
    if (!position_of(sequence, index, &position)) {
        return replace_bounds;
    }
    const uint32_t copied = copy_of(out, sequence, 0, size_of(sequence));
    if (copied == CLU_RT_NORMAL) {
        cluck::write_element(result_of(out), position, element);
    }
    return copied;
}

extern "C" uint32_t CLU_RT_sequence_addh(clu_slot *out, const void *handle, uint64_t element)
{
    const RuntimeArray *sequence = as_sequence(handle);
    const size_t size = size_of(sequence);
    const uint32_t created = new_sequence(out, uint64_t{size} + 1, sequence->elem_size);
    if (created == CLU_RT_NORMAL) {
        RuntimeArray *result = result_of(out);
        copy_elements(result, 0, sequence, 0, size);
        cluck::write_element(result, size, element);
    }
    return created;
}

extern "C" uint32_t CLU_RT_sequence_addl(clu_slot *out, const void *handle, uint64_t element)
{
    const RuntimeArray *sequence = as_sequence(handle);
    const size_t size = size_of(sequence);
    const uint32_t created = new_sequence(out, uint64_t{size} + 1, sequence->elem_size);
    if (created == CLU_RT_NORMAL) {
        RuntimeArray *result = result_of(out);
        cluck::write_element(result, 0, element);
        copy_elements(result, 1, sequence, 0, size);
    }
    return created;
}

extern "C" uint32_t CLU_RT_sequence_remh(clu_slot *out, const void *handle)
{
    const RuntimeArray *sequence = as_sequence(handle);
    if (sequence->size == 0) {
        return remh_bounds;
    }
    return copy_of(out, sequence, 0, size_of(sequence) - 1);
}

extern "C" uint32_t CLU_RT_sequence_reml(clu_slot *out, const void *handle)
{
    const RuntimeArray *sequence = as_sequence(handle);
    if (sequence->size == 0) {
        return reml_bounds;
    }
    return copy_of(out, sequence, 1, size_of(sequence) - 1);
}

extern "C" uint32_t CLU_RT_sequence_concat(clu_slot *out, const void *first_handle,
                                           const void *second_handle)
{
    const RuntimeArray *first = as_sequence(first_handle);
    const RuntimeArray *second = as_sequence(second_handle);
    // Each size is at most INT64_MAX, so the sum can't wrap.
    const uint64_t size = uint64_t{size_of(first)} + size_of(second);
    const uint32_t created = new_sequence(out, size, first->elem_size);
    if (created == CLU_RT_NORMAL) {
        RuntimeArray *result = result_of(out);
        copy_elements(result, 0, first, 0, size_of(first));
        copy_elements(result, size_of(first), second, 0, size_of(second));
    }
    return created;
}

// Index may be Size + 1, which takes nothing.
extern "C" uint32_t CLU_RT_sequence_subseq(clu_slot *out, const void *handle, int64_t index,
                                           int64_t count)
{
    const RuntimeArray *sequence = as_sequence(handle);
    if (index < 1 || index - 1 > sequence->size) {
        return subseq_bounds;
    }
    if (count < 0) {
        return subseq_negative_size;
    }
    const auto position = static_cast<size_t>(index - 1);
    const size_t available = size_of(sequence) - position;
    const auto wanted = static_cast<uint64_t>(count);
    return copy_of(out, sequence, position,
                   wanted < available ? static_cast<size_t>(wanted) : available);
}

extern "C" uint32_t CLU_RT_sequence_a2s(clu_slot *out, const void *array)
{
    return copy_of(out, as_sequence(array), 0, size_of(as_sequence(array)));
}

extern "C" uint32_t CLU_RT_sequence_s2a(clu_slot *out, const void *sequence)
{
    return copy_of(out, as_sequence(sequence), 0, size_of(as_sequence(sequence)));
}
