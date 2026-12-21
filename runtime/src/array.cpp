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
constexpr uint32_t fill_negative_size = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t fetch_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t store_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t bottom_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t top_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t remh_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t reml_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t trim_bounds = CLU_RT_FIRST_SIGNAL;
constexpr uint32_t trim_negative_size = CLU_RT_FIRST_SIGNAL + 1;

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

// Where the element with array_index `index` is in storage, or false unless
// Low <= index <= High.
bool position_of(const cluck::RuntimeArray *array, int64_t index, size_t *position)
{
    if (index < array->low) {
        return false;
    }
    // index >= Low, so the unsigned difference is exact even when the signed
    // one would overflow.
    const uint64_t offset = static_cast<uint64_t>(index) - static_cast<uint64_t>(array->low);
    if (offset >= static_cast<uint64_t>(array->size)) {
        return false;
    }
    *position = static_cast<size_t>(offset);
    return true;
}

void move_elements(cluck::RuntimeArray *array, size_t to, size_t from, size_t count)
{
    if (count == 0) {
        return;
    }
    auto *storage = static_cast<uint8_t *>(array->elements);
    const auto width = static_cast<size_t>(array->elem_size);
    std::memmove(storage + to * width, storage + from * width, count * width);
}

// Eight-byte storage is scanned, so a removed string or array left behind in
// it would stay alive for as long as the array does.
void clear_elements(cluck::RuntimeArray *array, size_t from, size_t count)
{
    if (count == 0) {
        return;
    }
    auto *storage = static_cast<uint8_t *>(array->elements);
    const auto width = static_cast<size_t>(array->elem_size);
    std::memset(storage + from * width, 0, count * width);
}

// Makes sure storage has room for one more element, growing it geometrically.
// A failed growth leaves the array unchanged. A legal size whose storage's
// byte count doesn't fit in a size_t is out of memory, as it is for fill.
uint32_t reserve_one_more(clu_slot *out, cluck::RuntimeArray *array)
{
    if (array->size == std::numeric_limits<int64_t>::max()) {
        return cluck::fail_size_overflow(out);
    }
    const uint64_t next_size = static_cast<uint64_t>(array->size) + 1;
    const size_t max_elements = max_capacity(array->elem_size);
    if (next_size > max_elements) {
        return cluck::fail_out_of_memory(out);
    }
    if (next_size <= array->capacity) {
        return CLU_RT_NORMAL;
    }
    size_t capacity = array->capacity == 0 ? 1 : array->capacity;
    if (capacity < next_size) {
        capacity = capacity > max_elements / 2 ? max_elements : capacity * 2;
    }
    const auto width = static_cast<size_t>(array->elem_size);
    void *elements = array->elements == nullptr ? cluck::new_elements(array->elem_size, capacity)
                                                : GC_REALLOC(array->elements, capacity * width);
    if (elements == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    array->elements = elements;
    array->capacity = capacity;
    return CLU_RT_NORMAL;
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

// A result goes at the start of its slot in its own width, so a one-byte
// element is one byte, as the outcome convention requires.
void cluck::read_element(clu_slot *out, const RuntimeArray *array, size_t position)
{
    const auto *storage = static_cast<const uint8_t *>(array->elements);
    if (array->elem_size == 1) {
        out[0].b = storage[position];
    } else {
        std::memcpy(&out[0], storage + position * sizeof(uint64_t), sizeof(uint64_t));
    }
}

void cluck::write_element(RuntimeArray *array, size_t position, uint64_t element)
{
    auto *storage = static_cast<uint8_t *>(array->elements);
    if (array->elem_size == 1) {
        storage[position] = static_cast<uint8_t>(element);
    } else {
        std::memcpy(storage + position * sizeof(element), &element, sizeof(element));
    }
}

uint32_t cluck::new_array(clu_slot *out, int64_t low, uint64_t size, int64_t elem_size)
{
    check_elem_size(elem_size);
    if (size > static_cast<uint64_t>(std::numeric_limits<int64_t>::max())) {
        return cluck::fail_size_overflow(out);
    }
    if (high_bound_overflows(low, static_cast<int64_t>(size))) {
        return cluck::fail_high_bound_overflow(out);
    }
    if (size > max_capacity(elem_size)) {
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
    auto *array = static_cast<cluck::RuntimeArray *>(out[0].p);
    array->elements = elements;
    array->size = static_cast<int64_t>(size);
    array->capacity = count;
    return CLU_RT_NORMAL;
}

// These plain C symbols are private compiler/runtime calls, not for native
// code. The compiler passes an explicit signed low bound (default 1), and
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
// program gigabytes of memory. A negative size predicts addl's, which need the
// same room as addh's.
extern "C" uint32_t CLU_RT_array_predict(clu_slot *out, int64_t low, int64_t size,
                                         int64_t elem_size)
{
    const uint32_t created = CLU_RT_array_create(out, low, elem_size);
    if (created != CLU_RT_NORMAL || size == 0) {
        return created;
    }
    constexpr size_t max_reservation = size_t{1} << 20;
    // Negating in unsigned arithmetic gives the magnitude even of INT64_MIN.
    const uint64_t predicted =
        size > 0 ? static_cast<uint64_t>(size) : 0 - static_cast<uint64_t>(size);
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
        return fill_negative_size;
    }
    const uint32_t created = cluck::new_array(out, low, static_cast<uint64_t>(size), elem_size);
    if (created != CLU_RT_NORMAL || size == 0) {
        return created;
    }
    auto *array = static_cast<cluck::RuntimeArray *>(out[0].p);
    const auto count = static_cast<size_t>(size);
    if (elem_size == 1) {
        std::memset(array->elements, static_cast<uint8_t>(element), count);
    } else {
        auto *words = static_cast<uint8_t *>(array->elements);
        for (size_t i = 0; i < count; ++i) {
            std::memcpy(words + i * sizeof(element), &element, sizeof(element));
        }
    }
    return CLU_RT_NORMAL;
}

// The array constructor's append. It gives back the array so that the
// constructor stays one expression.
extern "C" uint32_t CLU_RT_array_constructor_addh(clu_slot *out, void *handle, uint64_t element)
{
    const uint32_t status = CLU_RT_array_addh(out, handle, element);
    if (status == CLU_RT_NORMAL) {
        out[0].p = handle;
    }
    return status;
}

extern "C" uint32_t CLU_RT_array_addh(clu_slot *out, void *handle, uint64_t element)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    // The appended element's index is low + the old size. Subtracting the
    // nonnegative size from INT64_MAX avoids overflowing the check itself.
    if (array->low > std::numeric_limits<int64_t>::max() - array->size) {
        return cluck::fail_high_bound_overflow(out);
    }
    const uint32_t reserved = reserve_one_more(out, array);
    if (reserved != CLU_RT_NORMAL) {
        return reserved;
    }
    cluck::write_element(array, static_cast<size_t>(array->size), element);
    ++array->size;
    return CLU_RT_NORMAL;
}

// Shifting every element up one position keeps the storage simple, at the
// cost of time proportional to the size.
extern "C" uint32_t CLU_RT_array_addl(clu_slot *out, void *handle, uint64_t element)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    if (array->low == std::numeric_limits<int64_t>::min()) {
        return cluck::fail_low_bound_overflow(out);
    }
    const uint32_t reserved = reserve_one_more(out, array);
    if (reserved != CLU_RT_NORMAL) {
        return reserved;
    }
    move_elements(array, 1, 0, static_cast<size_t>(array->size));
    cluck::write_element(array, 0, element);
    ++array->size;
    --array->low;
    return CLU_RT_NORMAL;
}

// High drops by one, which is illegal only when Low is INT64_MIN and the
// array becomes empty.
extern "C" uint32_t CLU_RT_array_remh(clu_slot *out, void *handle)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    if (array->size == 0) {
        return remh_bounds;
    }
    if (high_bound_overflows(array->low, array->size - 1)) {
        return cluck::fail_high_bound_overflow(out);
    }
    const auto last = static_cast<size_t>(array->size - 1);
    cluck::read_element(out, array, last);
    clear_elements(array, last, 1);
    --array->size;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_reml(clu_slot *out, void *handle)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    if (array->size == 0) {
        return reml_bounds;
    }
    if (array->low == std::numeric_limits<int64_t>::max()) {
        return cluck::fail_low_bound_overflow(out);
    }
    cluck::read_element(out, array, 0);
    const auto rest = static_cast<size_t>(array->size - 1);
    move_elements(array, 0, 1, rest);
    clear_elements(array, rest, 1);
    --array->size;
    ++array->low;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_set_low(clu_slot *out, void *handle, int64_t low)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    if (high_bound_overflows(low, array->size)) {
        return cluck::fail_high_bound_overflow(out);
    }
    array->low = low;
    return CLU_RT_NORMAL;
}

// The kept elements start at array_index low, so making Low equal to low
// keeps their indexes. Low may be High + 1, which keeps nothing.
extern "C" uint32_t CLU_RT_array_trim(clu_slot *out, void *handle, int64_t low, int64_t size)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    // Once low >= Low is checked, the unsigned difference is exact, and
    // comparing it with Size avoids forming High + 1.
    const uint64_t offset = static_cast<uint64_t>(low) - static_cast<uint64_t>(array->low);
    if (low < array->low || offset > static_cast<uint64_t>(array->size)) {
        return trim_bounds;
    }
    if (size < 0) {
        return trim_negative_size;
    }
    const uint64_t available = static_cast<uint64_t>(array->size) - offset;
    const uint64_t wanted = static_cast<uint64_t>(size);
    const auto kept = static_cast<size_t>(wanted < available ? wanted : available);
    if (high_bound_overflows(low, static_cast<int64_t>(kept))) {
        return cluck::fail_high_bound_overflow(out);
    }
    move_elements(array, 0, static_cast<size_t>(offset), kept);
    clear_elements(array, kept, static_cast<size_t>(array->size) - kept);
    array->low = low;
    array->size = static_cast<int64_t>(kept);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_low(clu_slot *out, const void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    out[0].i = array->low;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_high(clu_slot *out, const void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    out[0].i = array->low + (array->size - 1);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_size(clu_slot *out, const void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    out[0].i = array->size;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_empty(clu_slot *out, const void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    out[0].b = array->size == 0 ? 1 : 0;
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_fetch(clu_slot *out, void *handle, int64_t index)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    size_t position;
    if (!position_of(array, index, &position)) {
        return fetch_bounds;
    }
    cluck::read_element(out, array, position);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_store(clu_slot *, void *handle, int64_t index, uint64_t element)
{
    auto *array = static_cast<cluck::RuntimeArray *>(handle);
    size_t position;
    if (!position_of(array, index, &position)) {
        return store_bounds;
    }
    cluck::write_element(array, position, element);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_bottom(clu_slot *out, void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    if (array->size == 0) {
        return bottom_bounds;
    }
    cluck::read_element(out, array, 0);
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_top(clu_slot *out, void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    if (array->size == 0) {
        return top_bounds;
    }
    cluck::read_element(out, array, static_cast<size_t>(array->size - 1));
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
