#include "outcome.h"
#include "string_internal.h"

#include <clu/abi.h>
#include <gc.h>

#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>

struct clu_root
{
    const void *value;
};

struct clu_foreign
{
    const clu_foreign_type *type;
    void *payload;
};

namespace
{
[[noreturn]] __attribute__((format(printf, 1, 2))) void native_panic(const char *format, ...)
{
    std::fflush(stdout);
    std::fputs("cluck: native panic: ", stderr);
    std::va_list arguments;
    va_start(arguments, format);
    std::vfprintf(stderr, format, arguments);
    va_end(arguments);
    std::fputc('\n', stderr);
    std::abort();
}

const cluck::RuntimeString *as_runtime(const clu_string *string)
{
    return reinterpret_cast<const cluck::RuntimeString *>(string);
}

void run_destroy(void *object, void *)
{
    const auto *foreign = static_cast<const clu_foreign *>(object);
    foreign->type->destroy(foreign->payload);
}

void not_registered(void *, void *)
{
}
} // namespace

extern "C" clu_status clu_fail(clu_slot *out, clu_string *message)
{
    if (message == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    out[0].p = message;
    return CLU_FAILURE;
}

extern "C" void clu_panic(const char *message)
{
    native_panic("%s", message != nullptr ? message : "(no message)");
}

extern "C" size_t clu_string_size(const clu_string *string)
{
    return static_cast<size_t>(as_runtime(string)->size);
}

extern "C" const uint8_t *clu_string_bytes(const clu_string *string)
{
    return cluck::string_bytes(as_runtime(string));
}

extern "C" clu_string *clu_string_new(const void *bytes, size_t size)
{
    return reinterpret_cast<clu_string *>(
        cluck::new_string(static_cast<const uint8_t *>(bytes), size));
}

extern "C" clu_status clu_string_cstr(clu_slot *out, const clu_string *string, const char **cstr)
{
    const size_t size = clu_string_size(string);
    const uint8_t *bytes = clu_string_bytes(string);
    if (size > 0 && std::memchr(bytes, 0, size) != nullptr) {
        static const char message[] = "string contains a NUL byte";
        return clu_fail(out, clu_string_new(message, sizeof(message) - 1));
    }
    // A string's size leaves room for its header, so adding the terminator
    // can't overflow.
    auto *copy = static_cast<char *>(GC_MALLOC_ATOMIC(size + 1));
    if (copy == nullptr) {
        return cluck::fail_out_of_memory(out);
    }
    if (size > 0) {
        std::memcpy(copy, bytes, size);
    }
    copy[size] = '\0';
    *cstr = copy;
    return CLU_NORMAL;
}

extern "C" void *clu_alloc(size_t size)
{
    return GC_MALLOC(size);
}

extern "C" clu_root *clu_root_new(const void *value)
{
    if (value == nullptr) {
        native_panic("clu_root_new: null value");
    }
    auto *root = static_cast<clu_root *>(GC_MALLOC_UNCOLLECTABLE(sizeof(clu_root)));
    if (root == nullptr) {
        return nullptr;
    }
    root->value = value;
    return root;
}

extern "C" void *clu_root_get(const clu_root *root)
{
    return const_cast<void *>(root->value);
}

extern "C" void clu_root_free(clu_root *root)
{
    if (root != nullptr) {
        GC_FREE(root);
    }
}

// GC_MALLOC, because a payload from clu_alloc is only kept alive by this
// object. The ordered GC_register_finalizer, rather than the _no_order
// variant, so that destroy never sees a payload whose referents were already
// destroyed. The cost is that a cycle through a payload is never destroyed,
// which native-abi.md states.
extern "C" clu_foreign *clu_foreign_new(const clu_foreign_type *type, void *payload)
{
    if (type == nullptr) {
        native_panic("clu_foreign_new: null type");
    }
    if (payload == nullptr) {
        native_panic("clu_foreign_new: null payload");
    }
    auto *object = static_cast<clu_foreign *>(GC_MALLOC(sizeof(clu_foreign)));
    if (object == nullptr) {
        return nullptr;
    }
    object->type = type;
    object->payload = payload;
    if (type->destroy != nullptr) {
        // When bdwgc can't allocate its record of the finalizer, it returns without registering
        // and leaves the old-finalizer output unchanged. A new object has no old finalizer, so
        // success sets it to null.
        GC_finalization_proc previous = not_registered;
        GC_register_finalizer(object, run_destroy, nullptr, &previous, nullptr);
        if (previous != nullptr) {
            return nullptr;
        }
    }
    return object;
}

extern "C" void *clu_foreign_payload(const clu_foreign *object, const clu_foreign_type *type)
{
    if (object->type != type) {
        native_panic("foreign type mismatch: expected %s, got %s", type->name,
                     object->type->name);
    }
    return object->payload;
}
