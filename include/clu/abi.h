#ifndef CLU_ABI_H
#define CLU_ABI_H

#include <stddef.h>
#include <stdint.h>

#if defined(_WIN32)
# define CLU_ABI_CALL __cdecl
# define CLU_ABI_EXPORT __declspec(dllexport)
#else
# define CLU_ABI_CALL
# define CLU_ABI_EXPORT __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define CLU_ABI_VERSION UINT32_C(1)

typedef uint64_t clu_value;
#define CLU_VALUE_INVALID UINT64_C(0)

typedef struct clu_context clu_context;
typedef struct clu_type_v1 clu_type_v1;
typedef struct clu_host_v1 clu_host_v1;
typedef struct clu_call_v1 clu_call_v1;

typedef uint32_t clu_status;
enum {
    CLU_STATUS_OK = 0,
    CLU_STATUS_SIGNAL = 1,
    CLU_STATUS_PANIC = 2
};

typedef uint32_t clu_iterator_status;
enum {
    CLU_ITERATOR_YIELD = 0,
    CLU_ITERATOR_DONE = 1,
    CLU_ITERATOR_SIGNAL = 2,
    CLU_ITERATOR_PANIC = 3
};

typedef uint32_t clu_export_kind;
enum {
    CLU_EXPORT_PROCEDURE = 1,
    CLU_EXPORT_ITERATOR = 2
};

typedef uint32_t clu_value_kind;
enum {
    CLU_VALUE_KIND_INVALID = 0,
    CLU_VALUE_KIND_NULL = 1,
    CLU_VALUE_KIND_BOOLEAN = 2,
    CLU_VALUE_KIND_INTEGER = 3,
    CLU_VALUE_KIND_REAL = 4,
    CLU_VALUE_KIND_CHARACTER = 5,
    CLU_VALUE_KIND_STRING = 6,
    CLU_VALUE_KIND_SEQUENCE = 7,
    CLU_VALUE_KIND_PROCEDURE = 8,
    CLU_VALUE_KIND_ITERATOR = 9,
    CLU_VALUE_KIND_SIGNAL = 10,
    CLU_VALUE_KIND_FOREIGN = 11,
    CLU_VALUE_KIND_OTHER = 255
};

struct clu_call_v1 {
    uint32_t abi_version;
    uint32_t struct_size;

    const clu_host_v1 *host;
    clu_context *context;

    const clu_value *arguments;
    uint32_t argument_count;
    uint32_t arguments_reserved;

    clu_value *results;
    uint32_t result_capacity;
    uint32_t result_count;

    const clu_type_v1 *const *type_arguments;
    uint32_t type_argument_count;
    uint32_t type_arguments_reserved;

    const clu_value *constant_arguments;
    uint32_t constant_argument_count;
    uint32_t constant_arguments_reserved;

    clu_value signal;
    const void *callee_data;

    void *reserved[4];
};

typedef clu_status
(CLU_ABI_CALL *clu_native_function_v1)(clu_call_v1 *call);

typedef clu_iterator_status
(CLU_ABI_CALL *clu_native_iterator_next_v1)(
    clu_call_v1 *call,
    void *state);

typedef void
(CLU_ABI_CALL *clu_native_iterator_close_v1)(
    const clu_host_v1 *host,
    clu_context *context,
    void *state);

typedef struct clu_native_iterator_v1 {
    uint32_t abi_version;
    uint32_t struct_size;
    void *state;
    clu_native_iterator_next_v1 next;
    clu_native_iterator_close_v1 close;
    void *reserved[4];
} clu_native_iterator_v1;

typedef clu_status
(CLU_ABI_CALL *clu_native_iterator_open_v1)(
    clu_call_v1 *call,
    clu_native_iterator_v1 *iterator);

typedef void
(CLU_ABI_CALL *clu_foreign_destroy_v1)(
    const clu_host_v1 *host,
    clu_context *context,
    void *payload);

typedef struct clu_foreign_type_v1 {
    uint32_t abi_version;
    uint32_t struct_size;
    const char *name;
    clu_foreign_destroy_v1 destroy;
    void *reserved[4];
} clu_foreign_type_v1;

typedef struct clu_native_export_v1 {
    uint32_t struct_size;
    clu_export_kind kind;

    const char *name;

    uint32_t argument_count;
    uint32_t result_count;
    uint32_t type_parameter_count;
    uint32_t constant_parameter_count;

    uint32_t flags;
    uint32_t flags_reserved;

    clu_native_function_v1 procedure;
    clu_native_iterator_open_v1 iterator_open;
    const void *callee_data;

    void *reserved[4];
} clu_native_export_v1;

#define CLU_MODULE_FLAG_THREAD_SAFE UINT32_C(1)

typedef struct clu_native_module_v1 {
    uint32_t abi_version;
    uint32_t struct_size;

    const char *module_name;
    uint32_t export_count;
    uint32_t flags;
    const clu_native_export_v1 *exports;

    void *reserved[4];
} clu_native_module_v1;

typedef const clu_native_module_v1 *
(CLU_ABI_CALL *clu_native_module_entry_v1)(void);

struct clu_host_v1 {
    uint32_t abi_version;
    uint32_t struct_size;

    void (CLU_ABI_CALL *panic_utf8)(
        clu_context *, const char *, size_t);

    int (CLU_ABI_CALL *retain)(
        clu_context *, clu_value);
    void (CLU_ABI_CALL *release)(
        clu_context *, clu_value);

    clu_value_kind (CLU_ABI_CALL *value_kind)(
        clu_context *, clu_value);

    clu_value (CLU_ABI_CALL *make_null)(
        clu_context *);
    int (CLU_ABI_CALL *is_null)(
        clu_context *, clu_value);

    clu_value (CLU_ABI_CALL *make_boolean)(
        clu_context *, int);
    int (CLU_ABI_CALL *get_boolean)(
        clu_context *, clu_value, int *);

    clu_value (CLU_ABI_CALL *make_int64)(
        clu_context *, int64_t);
    int (CLU_ABI_CALL *get_int64)(
        clu_context *, clu_value, int64_t *);

    clu_value (CLU_ABI_CALL *make_real64)(
        clu_context *, double);
    int (CLU_ABI_CALL *get_real64)(
        clu_context *, clu_value, double *);

    clu_value (CLU_ABI_CALL *make_character)(
        clu_context *, uint32_t);
    int (CLU_ABI_CALL *get_character)(
        clu_context *, clu_value, uint32_t *);

    clu_value (CLU_ABI_CALL *make_string_utf8)(
        clu_context *, const char *, size_t);
    int (CLU_ABI_CALL *get_string_utf8)(
        clu_context *, clu_value, const char **, size_t *);

    clu_value (CLU_ABI_CALL *make_sequence)(
        clu_context *, const clu_value *, uint32_t);
    int (CLU_ABI_CALL *sequence_length)(
        clu_context *, clu_value, uint32_t *);
    int (CLU_ABI_CALL *sequence_get)(
        clu_context *, clu_value, uint32_t, clu_value *);

    clu_value (CLU_ABI_CALL *make_signal_utf8)(
        clu_context *,
        const char *, size_t,
        const clu_value *, uint32_t);
    int (CLU_ABI_CALL *signal_name_utf8)(
        clu_context *, clu_value, const char **, size_t *);
    int (CLU_ABI_CALL *signal_argument_count)(
        clu_context *, clu_value, uint32_t *);
    int (CLU_ABI_CALL *signal_argument)(
        clu_context *, clu_value, uint32_t, clu_value *);

    const clu_type_v1 *(CLU_ABI_CALL *type_of)(
        clu_context *, clu_value);
    int (CLU_ABI_CALL *type_name_utf8)(
        clu_context *, const clu_type_v1 *,
        const char **, size_t *);
    int (CLU_ABI_CALL *find_type_operation_utf8)(
        clu_context *, const clu_type_v1 *,
        const char *, size_t, clu_value *);

    clu_status (CLU_ABI_CALL *call)(
        clu_context *,
        clu_value,
        const clu_value *, uint32_t,
        clu_value *, uint32_t, uint32_t *,
        clu_value *);

    clu_value (CLU_ABI_CALL *make_foreign)(
        clu_context *,
        const clu_foreign_type_v1 *,
        void *);
    int (CLU_ABI_CALL *get_foreign)(
        clu_context *,
        clu_value,
        const clu_foreign_type_v1 *,
        void **);

    void *reserved[16];
};

#define CLU_CALL_V1_MIN_SIZE \
    ((uint32_t)offsetof(clu_call_v1, reserved))
#define CLU_NATIVE_ITERATOR_V1_MIN_SIZE \
    ((uint32_t)offsetof(clu_native_iterator_v1, reserved))
#define CLU_FOREIGN_TYPE_V1_MIN_SIZE \
    ((uint32_t)offsetof(clu_foreign_type_v1, reserved))
#define CLU_NATIVE_EXPORT_V1_MIN_SIZE \
    ((uint32_t)offsetof(clu_native_export_v1, reserved))
#define CLU_NATIVE_MODULE_V1_MIN_SIZE \
    ((uint32_t)offsetof(clu_native_module_v1, reserved))
#define CLU_HOST_V1_MIN_SIZE \
    ((uint32_t)offsetof(clu_host_v1, reserved))

/*
 * Required exported symbol in a dynamically loaded native module.
 * It returns a pointer with static lifetime and performs no runtime calls.
 */
CLU_ABI_EXPORT const clu_native_module_v1 *
CLU_ABI_CALL clu_module_init_v1(void);

#ifdef __cplusplus
}
#endif

#endif
