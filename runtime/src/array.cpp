/// Definition of the Array generator for CLU.  This includes both the cluster
/// itself as well as supporting
// functions like constructors.

#include "array.h"
#include "array_internal.h"

#include <gc.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <new>

namespace
{
[[noreturn]] void array_failure(const char *message)
{
    std::fprintf(stderr, "CLU array runtime: %s\n", message);
    std::abort();
}

void check_elem_size(int64_t elem_size)
{
    if (elem_size != 1 && elem_size != 8) {
        array_failure("invalid elem_size (expected 1 or 8)");
    }
}

// High = low + size - 1 must be a legal int, even for an empty array.
bool high_bound_overflows(int64_t low, int64_t size)
{
    const int64_t max = std::numeric_limits<int64_t>::max();
    return size == 0 ? low == std::numeric_limits<int64_t>::min() : low > max - (size - 1);
}

// The most elements an array can hold: its size must be a legal int, and its
// storage's byte count must fit in a size_t.
size_t max_capacity(int64_t elem_size)
{
    const uint64_t max_size = std::numeric_limits<int64_t>::max();
    const uint64_t byte_limit = std::numeric_limits<size_t>::max() / static_cast<size_t>(elem_size);
    return static_cast<size_t>(byte_limit < max_size ? byte_limit : max_size);
}

// Where the element with array_index `index` is in storage. Aborts with
// "<operation>: bounds" unless Low <= index <= High.
size_t position_of(const cluck::RuntimeArray *array, int64_t index, const char *bounds)
{
    if (index < array->low) {
        array_failure(bounds);
    }
    // index >= Low, so the unsigned difference is exact even when the signed
    // one would overflow.
    const uint64_t offset = static_cast<uint64_t>(index) - static_cast<uint64_t>(array->low);
    if (offset >= static_cast<uint64_t>(array->size)) {
        array_failure(bounds);
    }
    return static_cast<size_t>(offset);
}

// A result goes at the start of its slot in its own width, so a one-byte
// element is one byte, as the outcome convention requires.
void read_element(clu_slot *out, const cluck::RuntimeArray *array, size_t position)
{
    const auto *storage = static_cast<const uint8_t *>(array->elements);
    if (array->elem_size == 1) {
        out[0].b = storage[position];
    } else {
        std::memcpy(&out[0], storage + position * sizeof(uint64_t), sizeof(uint64_t));
    }
}

void write_element(cluck::RuntimeArray *array, size_t position, uint64_t element)
{
    auto *storage = static_cast<uint8_t *>(array->elements);
    if (array->elem_size == 1) {
        storage[position] = static_cast<uint8_t>(element);
    } else {
        std::memcpy(storage + position * sizeof(element), &element, sizeof(element));
    }
}

// The caller has checked the element size and bounds.
uint32_t new_empty_array(clu_slot *out, int64_t low, int64_t elem_size)
{
    void *header = GC_MALLOC(sizeof(cluck::RuntimeArray));
    if (header == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = new (header) cluck::RuntimeArray{low, 0, 0, elem_size, nullptr};
    return CLU_RT_NORMAL;
}
} // namespace

// These plain C symbols are private compiler/runtime calls, not Native ABI v1
// exports. The compiler passes an explicit signed low bound (default 1), and
// element words contain opaque bits: eight bytes for ints, binary64 reals and
// pointers, or one low-order byte for bools, chars and nulls. Narrow by value
// so storage is independent of host endianness. Pointer words are never owned.
//
// The header is the mutable object's stable identity; only its separate storage
// moves during geometric growth. Both come from the garbage collector. The
// header and eight-byte element storage are scanned for pointers, because an
// element word may be a string or array; one-byte elements never are, so their
// storage is pointer-free. Even an empty array must have a representable high
// bound, low - 1. A High or Size that isn't a legal int signals failure, as the
// manual requires, and so does a failed allocation. An invalid elem_size is a
// compiler bug, so it aborts; no exception may cross this C boundary.
extern "C" uint32_t CLU_RT_array_create(clu_slot *out, int64_t low, int64_t elem_size)
{
    check_elem_size(elem_size);
    if (high_bound_overflows(low, 0)) {
        return cluck::fail_high_bound_overflow(out);
    }
    return new_empty_array(out, low, elem_size);
}

extern "C" uint32_t CLU_RT_array_new(clu_slot *out, int64_t elem_size)
{
    return CLU_RT_array_create(out, 1, elem_size);
}

// The prediction is only a hint, so storage that can't be allocated reserves
// nothing instead of failing. The reservation is capped because the collector
// clears and scans what it hands out, and a wild guess shouldn't cost the
// program gigabytes of memory. A negative size predicts addl's, which don't
// exist yet, so it reserves nothing.
extern "C" uint32_t CLU_RT_array_predict(clu_slot *out, int64_t low, int64_t size,
                                         int64_t elem_size)
{
    const uint32_t created = CLU_RT_array_create(out, low, elem_size);
    if (created != CLU_RT_NORMAL || size <= 0) {
        return created;
    }
    constexpr size_t max_reservation = size_t{1} << 20;
    const auto predicted = static_cast<uint64_t>(size);
    const auto capacity =
        static_cast<size_t>(predicted < max_reservation ? predicted : max_reservation);
    auto *array = static_cast<cluck::RuntimeArray *>(out[0].p);
    void *elements = cluck::new_elements(elem_size, capacity);
    if (elements != nullptr) {
        array->elements = elements;
        array->capacity = capacity;
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_fill(clu_slot *out, int64_t low, int64_t size, uint64_t element,
                                      int64_t elem_size)
{
    check_elem_size(elem_size);
    if (size < 0) {
        array_failure("fill: negative_size");
    }
    if (high_bound_overflows(low, size)) {
        return cluck::fail_high_bound_overflow(out);
    }
    if (static_cast<uint64_t>(size) > max_capacity(elem_size)) {
        return cluck::fail_out_of_memory(out);
    }
    const uint32_t created = new_empty_array(out, low, elem_size);
    if (created != CLU_RT_NORMAL || size == 0) {
        return created;
    }
    const auto count = static_cast<size_t>(size);
    void *elements = cluck::new_elements(elem_size, count);
    if (elements == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    if (elem_size == 1) {
        std::memset(elements, static_cast<uint8_t>(element), count);
    } else {
        auto *words = static_cast<uint8_t *>(elements);
        for (size_t i = 0; i < count; ++i) {
            std::memcpy(words + i * sizeof(element), &element, sizeof(element));
        }
    }
    auto *array = static_cast<cluck::RuntimeArray *>(out[0].p);
    array->elements = elements;
    array->size = size;
    array->capacity = count;
    return CLU_RT_NORMAL;
}

// A failed growth leaves the array unchanged. A legal size whose storage's byte
// count doesn't fit in a size_t is out of memory, as it is for fill.
extern "C" uint32_t CLU_RT_array_constructor_addh(clu_slot *out, void *handle, uint64_t element)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    const int64_t max_size = std::numeric_limits<int64_t>::max();
    if (array->size == max_size) {
        return cluck::fail_size_overflow(out);
    }
    // The appended element's index is low + the old size. Subtracting the
    // nonnegative size from INT64_MAX avoids overflowing the check itself.
    if (array->low > max_size - array->size) {
        return cluck::fail_high_bound_overflow(out);
    }
    const uint64_t next_size = static_cast<uint64_t>(array->size) + 1;
    const size_t width = static_cast<size_t>(array->elem_size);
    const size_t max_elements = max_capacity(array->elem_size);
    if (next_size > max_elements) {
        return cluck::fail_out_of_memory(out);
    }
    if (next_size > array->capacity) {
        size_t capacity = array->capacity == 0 ? 1 : array->capacity;
        if (capacity < next_size) {
            capacity = capacity > max_elements / 2 ? max_elements : capacity * 2;
        }
        void *elements = array->elements == nullptr
                             ? cluck::new_elements(array->elem_size, capacity)
                             : GC_REALLOC(array->elements, capacity * width);
        if (elements == nullptr) {
            return cluck::fail_out_of_memory(out);
        }
        array->elements = elements;
        array->capacity = capacity;
    }
    write_element(array, static_cast<size_t>(array->size), element);
    ++array->size;
    out[0].p = handle;
    return CLU_RT_NORMAL;
}

// An index outside the bounds aborts until declared signals exist, like
// fill's negative_size, so it never changes the array.
extern "C" uint32_t CLU_RT_array_fetch(clu_slot *out, void *handle, int64_t index)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    read_element(out, array, position_of(array, index, "fetch: bounds"));
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_store(clu_slot *, void *handle, int64_t index, uint64_t element)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    write_element(array, position_of(array, index, "store: bounds"), element);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_bottom(clu_slot *out, void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    if (array->size == 0) {
        array_failure("bottom: bounds");
    }
    read_element(out, array, 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_top(clu_slot *out, void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    if (array->size == 0) {
        array_failure("top: bounds");
    }
    read_element(out, array, static_cast<size_t>(array->size - 1));
    return CLU_RT_NORMAL;
}

void *cluck::new_elements(int64_t elem_size, size_t capacity)
{
    const size_t bytes = capacity * static_cast<size_t>(elem_size);
    return elem_size == 1 ? GC_MALLOC_ATOMIC(bytes) : GC_MALLOC(bytes);
}

// Constructors for Arrays.

Array __Array_construct(size_t low_bound, void *data, size_t len, size_t item_size)
{
    Array arr;
    if (len > 0) {
        if (item_size != 0 && len > std::numeric_limits<size_t>::max() / item_size) {
            array_failure("byte count overflow");
        }
        const size_t bytes = len * item_size;
        arr.data = item_size == 1 ? GC_MALLOC_ATOMIC(bytes) : GC_MALLOC(bytes);
        if (arr.data == nullptr) {
            array_failure("element storage allocation failed");
        }
        std::memcpy(arr.data, data, bytes);
    } else {
        arr.data = nullptr;
    }
    arr.low_bound = low_bound;
    arr.high_bound = low_bound + len - 1;
    arr.capacity = len;
    return arr;
}
