#include "iterator.h"
#include "array.h"
#include "array_internal.h"
#include "string_internal.h"

extern "C" uint32_t CLU_RT_int_from_to_by(clu_slot *, clu_body body, void *env,
                                          int64_t first, int64_t last, int64_t step)
{
    int64_t value = first;
    while (step == 0 || (step > 0 ? value <= last : value >= last)) {
        const clu_slot item{.i = value};
        if (body(env, &item) == CLU_RT_STOP) {
            return CLU_RT_NORMAL;
        }
        // A sum outside the int range is necessarily past the endpoint.
        if (__builtin_add_overflow(value, step, &value)) {
            break;
        }
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_int_from_to(clu_slot *out, clu_body body, void *env,
                                       int64_t first, int64_t last)
{
    return CLU_RT_int_from_to_by(out, body, env, first, last, 1);
}

extern "C" uint32_t CLU_RT_string_chars(clu_slot *, clu_body body, void *env, const void *handle)
{
    const auto *string = static_cast<const cluck::RuntimeString *>(handle);
    for (int64_t i = 0; i < string->size; ++i) {
        const clu_slot item{.b = cluck::string_bytes(string)[i]};
        if (body(env, &item) == CLU_RT_STOP) {
            return CLU_RT_NORMAL;
        }
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_indexes(clu_slot *, clu_body body, void *env, void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    const int64_t low = array->low;
    const int64_t size = array->size;
    for (int64_t i = 0; i < size; ++i) {
        const clu_slot item{.i = low + i};
        if (body(env, &item) == CLU_RT_STOP) {
            return CLU_RT_NORMAL;
        }
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_array_elements(clu_slot *out, clu_body body, void *env, void *handle)
{
    const auto *array = static_cast<const cluck::RuntimeArray *>(handle);
    // Appendix II fixes the indexes at entry but fetches from the current array.
    const int64_t low = array->low;
    const int64_t size = array->size;
    for (int64_t i = 0; i < size; ++i) {
        clu_slot item;
        if (CLU_RT_array_fetch(&item, handle, low + i) != CLU_RT_NORMAL) {
            return cluck::fail_unhandled_bounds(out);
        }
        if (body(env, &item) == CLU_RT_STOP) {
            return CLU_RT_NORMAL;
        }
    }
    return CLU_RT_NORMAL;
}

extern "C" uint32_t CLU_RT_sequence_elements(clu_slot *out, clu_body body, void *env, void *handle)
{
    return CLU_RT_array_elements(out, body, env, handle);
}

extern "C" uint32_t CLU_RT_sequence_indexes(clu_slot *out, clu_body body, void *env, void *handle)
{
    return CLU_RT_array_indexes(out, body, env, handle);
}
