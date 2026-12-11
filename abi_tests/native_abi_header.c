/* The example from cluck_internals/native-abi.md, which must compile unchanged. */

#include <clu/abi.h>

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* env_get = proc (name: string) returns (string) signals (not_found) */
enum { ENV_NOT_FOUND = CLU_FIRST_SIGNAL };

clu_status env_get(clu_slot *out, const clu_string *name)
{
    const char *cname;
    clu_status status = clu_string_cstr(out, name, &cname);
    if (status != CLU_NORMAL)
        return status;

    const char *value = getenv(cname);
    if (value == NULL)
        return ENV_NOT_FOUND;

    clu_string *result = clu_string_new(value, strlen(value));
    if (result == NULL)
        return clu_fail(out, NULL);
    out[0].p = result;
    return CLU_NORMAL;
}

typedef struct log_file {
    FILE *file;
} log_file;

static void log_file_destroy(void *payload)
{
    log_file *log = payload;
    if (log->file != NULL)
        fclose(log->file);
}

static const clu_foreign_type log_file_type = {"log_file", log_file_destroy};

/* A destroy callback that runs during the allocation may call strerror and overwrite its text, so
   copy the text first. */
static clu_string *errno_message(void)
{
    char reason[256];
    snprintf(reason, sizeof reason, "%s", strerror(errno));
    return clu_string_new(reason, strlen(reason));
}

/* log_open = proc (path: string) returns (log_file) signals (cant_open(string)) */
enum { LOG_CANT_OPEN = CLU_FIRST_SIGNAL };

clu_status log_open(clu_slot *out, const clu_string *path)
{
    const char *cpath;
    clu_status status = clu_string_cstr(out, path, &cpath);
    if (status != CLU_NORMAL)
        return status;

    FILE *file = fopen(cpath, "a");
    if (file == NULL) {
        clu_string *message = errno_message();
        if (message == NULL)
            return clu_fail(out, NULL);
        out[0].p = message;
        return LOG_CANT_OPEN;
    }

    log_file *log = clu_alloc(sizeof *log);
    clu_foreign *object = log == NULL ? NULL : clu_foreign_new(&log_file_type, log);
    if (object == NULL) {
        fclose(file);
        return clu_fail(out, NULL);
    }
    log->file = file;
    out[0].p = object;
    return CLU_NORMAL;
}

/* log_close = proc (log: log_file) */
clu_status log_close(clu_slot *out, clu_foreign *object)
{
    (void)out;
    log_file *log = clu_foreign_payload(object, &log_file_type);
    if (log->file != NULL) {
        fclose(log->file);
        log->file = NULL;
    }
    return CLU_NORMAL;
}

/* file_chunks = iter (path: string) yields (string) signals (cant_open(string)) */
enum { CHUNKS_CANT_OPEN = CLU_FIRST_SIGNAL };

clu_status file_chunks(clu_slot *out, clu_body body, void *env, const clu_string *path)
{
    const char *cpath;
    clu_status status = clu_string_cstr(out, path, &cpath);
    if (status != CLU_NORMAL)
        return status;

    FILE *file = fopen(cpath, "rb");
    if (file == NULL) {
        clu_string *message = errno_message();
        if (message == NULL)
            return clu_fail(out, NULL);
        out[0].p = message;
        return CHUNKS_CANT_OPEN;
    }

    char buffer[4096];
    for (;;) {
        size_t size = fread(buffer, 1, sizeof buffer, file);
        if (ferror(file)) {
            status = clu_fail(out, errno_message());
            break;
        }
        if (size == 0)
            break;
        clu_slot item[1];
        item[0].p = clu_string_new(buffer, size);
        if (item[0].p == NULL) {
            status = clu_fail(out, NULL);
            break;
        }
        if (body(env, item) == CLU_STOP)
            break;
    }
    fclose(file);
    return status;
}

_Static_assert(sizeof(clu_slot) == 8, "a slot is 8 bytes");
_Static_assert(_Alignof(clu_slot) == 8, "a slot is 8-byte aligned");
_Static_assert(sizeof(clu_status) == 4, "a status is a uint32_t");
