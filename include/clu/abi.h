#ifndef CLU_ABI_H
#define CLU_ABI_H

/*
 * This header declares the public C ABI that native C libraries use to provide CLU procedures to
 * cluck programs. Read cluck_internals/native-abi.md for the full specification.
 *
 * A native procedure is a C function with external linkage and this signature:
 *
 *     clu_status name(clu_slot *out, <arguments>);
 *
 * Arguments follow the outcome buffer out in CLU parameter order. Native symbol names must not
 * start with CLU_ or clu_.
 *
 * A native iterator is a C function with external linkage and this signature:
 *
 *     clu_status name(clu_slot *out, clu_body body, void *env, <arguments>);
 *
 * It calls body once for each item it yields. See clu_body.
 *
 * CLU types map to C argument types and clu_slot members as follows:
 *
 *     CLU type      C argument          Slot  Value
 *     int           int64_t             i     64-bit signed integer
 *     real          double              r     zero of either sign or a normal finite number
 *     bool          uint8_t             b     0 or 1
 *     char          uint8_t             b     byte from 0 to 255
 *     null          uint8_t             b     0
 *     string        const clu_string *  p     CLU string, never NULL
 *     foreign type  clu_foreign *       p     foreign object, never NULL
 *
 * A cluck program runs CLU code on one thread. A native procedure may use CLU values and call
 * clu_* functions only on the thread that called it. A thread that a C library starts must not use
 * CLU values or call any clu_* function.
 *
 * The collector scans the stack, registers, and its own heap. CLU values in arguments, local
 * variables, and the outcome buffer stay alive with no extra work. The collector does not scan
 * memory from malloc or memory that a C library owns. Use clu_root_new to keep a CLU value alive
 * when only non-collected memory holds a reference to it.
 */

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * A clu_slot is an 8-byte slot in the outcome buffer. A native procedure writes its results or
 * signal values into an array of these slots.
 *
 * - i holds a CLU int.
 * - r holds a CLU real. The value must be zero of either sign or a normal finite number. Returning
 *   any other double causes the caller to abort.
 * - b holds a CLU bool, char, or null. A bool must be exactly 0 or 1. A char is a byte from 0 to
 *   255. A null is 0.
 * - p holds a clu_string * for a CLU string or a clu_foreign * for a foreign object. Neither
 *   pointer may be NULL. Because p is not const, a native procedure that returns a const
 *   clu_string * argument casts const away. CLU strings are immutable, so native code must not
 *   write through p.
 */
typedef union clu_slot {
    int64_t i;
    double r;
    uint8_t b;
    void *p;
} clu_slot;

/*
 * A clu_status is the return value of a native procedure. It tells the caller whether the
 * procedure returned normally, signalled failure, or signalled a declared exception.
 *
 * A native procedure writes exactly the slots its returned status implies, and no others. The
 * contents of the outcome buffer on entry are undefined. The caller sizes the outcome buffer for
 * at least the largest of three counts: 1, the number of results, and the most values that any
 * declared exception carries. Returning any status outside the procedure's CLU signature causes
 * the caller to abort.
 */
typedef uint32_t clu_status;

/*
 * CLU_NORMAL indicates a normal return. The native procedure writes result k to out[k], starting
 * at index 0.
 */
#define CLU_NORMAL UINT32_C(0)

/*
 * CLU_FAILURE indicates the failure signal. Slot out[0].p holds the non-null clu_string * message.
 * Use clu_fail to return this status.
 */
#define CLU_FAILURE UINT32_C(1)

/*
 * CLU_FIRST_SIGNAL is the first status number for declared exceptions. Declared exception numbers
 * start at CLU_FIRST_SIGNAL and follow the byte order of the lowercase exception names, not the
 * order in the CLU signals clause. For signals (zero, negative(int)), negative is 2 and zero is 3.
 * The native procedure writes signal value k to out[k], starting at index 0.
 */
#define CLU_FIRST_SIGNAL UINT32_C(2)

/*
 * A clu_body runs the body of the for statement that called a native iterator. The iterator calls
 * body(env, values) once for each item, with the env it received. values points to one slot for
 * each value in the item, in the order of the yields clause, filled as for results. For an item
 * with no values, values may be NULL. The body reads the slots before it returns, so the iterator
 * may reuse them for the next item.
 *
 * The body returns CLU_NEXT or CLU_STOP. It always returns: no CLU exception, break or return in
 * the loop body passes through the iterator. The iterator calls body only on its own thread, and
 * only until it returns. It must not keep body or env after it returns.
 */
typedef uint32_t (*clu_body)(void *env, const clu_slot *values);

/* CLU_NEXT asks the native iterator for its next item. */
#define CLU_NEXT UINT32_C(0)

/*
 * CLU_STOP ends the native iterator. The iterator must not call body again. It releases what it
 * holds and returns CLU_NORMAL without writing to its outcome buffer.
 */
#define CLU_STOP UINT32_C(1)

/*
 * A clu_string is an opaque, immutable CLU string. It holds a sequence of bytes that may contain
 * any byte, including NUL, and does not need to be valid UTF-8. libcluck owns the layout and may
 * change it. Use clu_string_size, clu_string_bytes, clu_string_new, and clu_string_cstr to work
 * with CLU strings.
 */
typedef struct clu_string clu_string;

/*
 * A clu_foreign is an opaque foreign object that wraps native state as a CLU value. The collector
 * manages its lifetime. Create a foreign object with clu_foreign_new and read its payload with
 * clu_foreign_payload.
 */
typedef struct clu_foreign clu_foreign;

/*
 * A clu_root is an opaque root that keeps a CLU value alive while only non-collected memory holds
 * a reference to it. Create a root with clu_root_new, read its value with clu_root_get, and
 * release it with clu_root_free.
 */
typedef struct clu_root clu_root;

/*
 * A clu_foreign_type describes a foreign object type. Every clu_foreign_type must have static
 * lifetime. Its address identifies the type in clu_foreign_payload checks.
 */
typedef struct clu_foreign_type {
    /* name is a NUL-terminated type name that libcluck prints in diagnostic messages. */
    const char *name;

    /*
     * destroy is an optional cleanup callback that the collector calls at most once with the
     * foreign object's payload after the foreign object becomes unreachable. Set destroy to NULL
     * if the payload needs no cleanup.
     *
     * The collector does not guarantee when destroy runs, or that it runs before the program
     * exits. It can run during any allocation, including one inside a native procedure of the same
     * library. If the payload came from clu_alloc, the collector frees it with the foreign object,
     * so destroy must not free it. If the payload came from malloc, destroy frees it.
     *
     * destroy must not signal or call CLU code. The only ABI function destroy may call is
     * clu_root_free. A type that holds a resource such as a file or connection should also provide
     * an explicit close operation. That close operation leaves the payload in a closed state, and
     * destroy handles both states. If a payload refers to its own foreign object, directly or
     * through other values, the foreign object stays alive forever and destroy never runs.
     */
    void (*destroy)(void *payload);
} clu_foreign_type;

/*
 * clu_fail stores message in slot 0 of the outcome buffer out and returns CLU_FAILURE. If message
 * is NULL, clu_fail stores "out of memory" instead. libcluck builds that string at startup, so
 * clu_fail allocates nothing and works when the heap is full.
 *
 * The collector owns the CLU string in out[0].p. CLU code can catch a native failure like any
 * other failure. Passing the result of clu_string_new directly turns an allocation failure into an
 * out-of-memory failure:
 *
 *     return clu_fail(out, clu_string_new(text, strlen(text)));
 */
clu_status clu_fail(clu_slot *out, clu_string *message);

/*
 * clu_panic flushes stdout, prints "cluck: native panic: <message>" to stderr and aborts the
 * process. message is a NUL-terminated C string. This function never returns, and CLU code cannot
 * catch it.
 *
 * Use clu_panic only for a broken invariant, such as corrupt native state. Report any condition a
 * caller can cause or recover from as a signal instead.
 */
__attribute__((noreturn)) void clu_panic(const char *message);

/*
 * clu_string_size returns the length of string in bytes. string must not be NULL. A CLU string may
 * contain any byte, including NUL, and does not need to be valid UTF-8. This function allocates
 * nothing and cannot fail.
 */
size_t clu_string_size(const clu_string *string);

/*
 * clu_string_bytes returns a pointer to the raw bytes of string. string must not be NULL. The
 * bytes are not NUL-terminated and have length clu_string_size(string). For an empty string, the
 * returned pointer may be NULL.
 *
 * The CLU string owns its bytes. The returned pointer stays valid while string remains reachable
 * to the collector. Never write through the returned pointer, because CLU strings are immutable.
 * This function allocates nothing and cannot fail.
 */
const uint8_t *clu_string_bytes(const clu_string *string);

/*
 * clu_string_new allocates a new CLU string and copies size bytes from bytes into it. bytes may be
 * NULL when size is 0. It returns the new CLU string, or NULL if the collector cannot allocate it
 * or if size is too large for a CLU string.
 *
 * The collector owns the returned CLU string. Never pass it to free. The caller keeps ownership of
 * bytes and may modify or free it after this call returns.
 */
clu_string *clu_string_new(const void *bytes, size_t size);

/*
 * clu_string_cstr allocates a NUL-terminated copy of string, stores it in *cstr, and returns
 * CLU_NORMAL. out is the outcome buffer. string and cstr must not be NULL.
 *
 * If string contains a NUL byte, clu_string_cstr stores the message "string contains a NUL byte"
 * in out[0].p and returns CLU_FAILURE. If allocation fails, it stores "out of memory" in out[0].p
 * and returns CLU_FAILURE. Call clu_string_cstr before writing any results to out, and return its
 * status if it fails:
 *
 *     const char *path;
 *     clu_status status = clu_string_cstr(out, name, &path);
 *     if (status != CLU_NORMAL)
 *         return status;
 *
 * The collector owns the copy. Never pass it to free. The pointer stays valid while the native
 * procedure holds it in a local variable. If a C library keeps the pointer after the native
 * procedure returns, the C library must copy it.
 */
clu_status clu_string_cstr(clu_slot *out, const clu_string *string, const char **cstr);

/*
 * clu_alloc allocates size zero-filled bytes from the collector's scanned heap. It returns a
 * pointer to the memory, or NULL if allocation fails. The memory is aligned for any C object type,
 * as memory from malloc is.
 *
 * The collector owns the memory and frees it after it becomes unreachable. Never pass the pointer
 * to free. Because the collector scans this memory, CLU values stored in it stay alive for as long
 * as the memory does. Use clu_alloc for a foreign object's payload and for scratch space that
 * would otherwise need free on every error path.
 *
 * Never give clu_alloc memory to a C library that keeps the pointer after the call returns. The
 * collector cannot see the library's copy of the pointer and frees the memory while the library
 * still uses it.
 */
void *clu_alloc(size_t size);

/*
 * clu_root_new creates a root that keeps value alive until clu_root_free frees it. value must be a
 * non-null CLU string, foreign object, or pointer from clu_alloc. clu_root_new panics if value is
 * NULL. It returns a new root, or NULL if allocation fails.
 *
 * The caller owns the root and must pass it to clu_root_free when finished. A root that is never
 * freed keeps value alive for the rest of the program. A root is for a value whose only reference
 * is in memory from malloc or memory that a C library owns. Do not root values held in local
 * variables, arguments, or clu_alloc memory, because the collector already scans those.
 */
clu_root *clu_root_new(const void *value);

/*
 * clu_root_get returns the CLU value stored in root. root must be a live root that clu_root_new
 * returned. Using root after clu_root_free is undefined behavior.
 *
 * The returned pointer stays valid while root remains live or while the collector can reach the
 * pointer from scanned memory. Because the return type is void *, never write through the pointer
 * if the rooted value is an immutable CLU string. This function allocates nothing and cannot fail.
 */
void *clu_root_get(const clu_root *root);

/*
 * clu_root_free frees root so the collector can reclaim its value once no other references remain.
 * Calling clu_root_free(NULL) does nothing. Freeing a root twice or using it after clu_root_free
 * is undefined behavior.
 *
 * clu_root_free is the only ABI function that a foreign object's destroy callback may call.
 */
void clu_root_free(clu_root *root);

/*
 * clu_foreign_new allocates a foreign object holding payload with type descriptor type. type must
 * point to a clu_foreign_type with static lifetime. payload must come from clu_alloc or malloc. If
 * type->destroy is not NULL, clu_foreign_new registers it to run after the foreign object becomes
 * unreachable.
 *
 * clu_foreign_new panics if type or payload is NULL. It returns NULL if allocation fails, and the
 * caller still owns payload. On success, the foreign object owns payload, and the collector owns
 * the foreign object.
 *
 * A payload from clu_alloc can hold CLU values directly. The collector frees a clu_alloc payload
 * with its foreign object, so destroy must not free it. A payload from malloc needs a root from
 * clu_root_new for each CLU value it holds. Its destroy callback frees the malloc payload. If
 * payload refers to its own foreign object, directly or through other values, the foreign object
 * stays alive forever and destroy never runs.
 */
clu_foreign *clu_foreign_new(const clu_foreign_type *type, void *payload);

/*
 * clu_foreign_payload returns the payload of object after verifying that its type descriptor
 * matches type by pointer address. object must be a non-null foreign object, and type must be a
 * non-null pointer to the expected clu_foreign_type.
 *
 * If object has another type, clu_foreign_payload panics and prints both type names.
 *
 * The foreign object keeps ownership of the payload. Never free the returned pointer directly. The
 * returned pointer stays valid while object remains reachable to the collector. This function
 * allocates nothing.
 */
void *clu_foreign_payload(const clu_foreign *object, const clu_foreign_type *type);

#ifdef __cplusplus
}
#endif

#endif
