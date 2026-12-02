#ifndef CLU_ABI_H
#define CLU_ABI_H

/* The cluck native ABI. cluck_internals/native-abi.md is the specification. */

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef union clu_slot {
    int64_t i;
    double r;
    uint8_t b;
    void *p;
} clu_slot;

typedef uint32_t clu_status;

#define CLU_NORMAL UINT32_C(0)
#define CLU_FAILURE UINT32_C(1)
#define CLU_FIRST_SIGNAL UINT32_C(2)

typedef struct clu_string clu_string;
typedef struct clu_foreign clu_foreign;
typedef struct clu_root clu_root;

typedef struct clu_foreign_type {
    const char *name;
    void (*destroy)(void *payload);
} clu_foreign_type;

clu_status clu_fail(clu_slot *out, clu_string *message);
__attribute__((noreturn)) void clu_panic(const char *message);

size_t clu_string_size(const clu_string *string);
const uint8_t *clu_string_bytes(const clu_string *string);
clu_string *clu_string_new(const void *bytes, size_t size);
clu_status clu_string_cstr(clu_slot *out, const clu_string *string, const char **cstr);

void *clu_alloc(size_t size);

clu_root *clu_root_new(const void *value);
void *clu_root_get(const clu_root *root);
void clu_root_free(clu_root *root);

clu_foreign *clu_foreign_new(const clu_foreign_type *type, void *payload);
void *clu_foreign_payload(const clu_foreign *object, const clu_foreign_type *type);

#ifdef __cplusplus
}
#endif

#endif
