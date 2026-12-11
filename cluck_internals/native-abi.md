# The native ABI

This is how a C library provides CLU procedures to a cluck program. A native procedure uses the same
calling convention as compiled CLU and libcluck. `exceptions.md` describes that convention. Compiled
code calls a native procedure directly, the way it calls a `CLU_RT_*` function, with no wrapper
function between them.

`include/clu/abi.h` declares the C side. Native code includes it as:

```c
#include <clu/abi.h>
```

libcluck defines the `clu_*` functions in `runtime/src/native_abi.cpp`. The compiler has no way to
declare a native procedure yet. This document is the specification for both.

## Scope

The ABI is for cluck on Linux and macOS, with gcc or clang. A native library is linked statically
into the program, alongside libcluck. The ABI relies on cluck's non-moving garbage collector, so it
does not work with other CLU implementations. That is deliberate. The ABI matches cluck so native
code and compiled code share one convention.

Nothing outside the cluck repository uses the ABI yet, so it changes in place rather than by version
number.

The ABI omits these until a language feature or a native library needs them:

- arrays and byte buffers;
- calling a CLU procedure value from C, which depends on procedure values;
- native iterators, which depend on iterators;
- parameterized native procedures;
- loading a native library at run time;
- calling into CLU from more than one thread.

## A native procedure

A native procedure is a C function with external linkage:

```c
clu_status name(clu_slot *out, <arguments>);
```

The interface that declares a native procedure to the compiler gives its CLU name, its CLU type and
its C symbol. The interface's syntax isn't designed yet. A native symbol must not start with `CLU_`
or `clu_`. Compiled CLU procedures use `CLU_proc_`, libcluck uses `CLU_RT_`, and the ABI uses
`clu_`.

Arguments follow `out`, the outcome buffer, in the order of the CLU parameters. This table shows the
C argument type and `clu_slot` member for each CLU type:

| CLU type       | C argument           | Slot member | Value                                                |
| -------------- | -------------------- | ----------- | ---------------------------------------------------- |
| `int`          | `int64_t`            | `i`         | The integer.                                         |
| `real`         | `double`             | `r`         | Zero of either sign, or a normal finite number.      |
| `bool`         | `uint8_t`            | `b`         | 0 or 1.                                              |
| `char`         | `uint8_t`            | `b`         | The character's byte, 0 to 255.                      |
| `null`         | `uint8_t`            | `b`         | 0. It carries no information.                        |
| `string`       | `const clu_string *` | `p`         | A CLU string. It is never null.                      |
| a foreign type | `clu_foreign *`      | `p`         | A foreign object, described below. It is never null. |

`clu_slot` is the same union that compiled code uses:

```c
typedef union clu_slot {
    int64_t i;
    double r;
    uint8_t b;
    void *p;
} clu_slot;
```

The `p` member of `clu_slot` is not `const`, so a native procedure that returns a string argument
casts `const` away. Strings are immutable, so native code must not write through the pointer.

## Returning and signalling

A native procedure returns a status and puts its results, or its signal's values, in the outcome
buffer.

| Status                        | Meaning                                                                           |
| ----------------------------- | --------------------------------------------------------------------------------- |
| `CLU_NORMAL` (0)              | The procedure returned normally. Result `k` is in slot `k`.                       |
| `CLU_FAILURE` (1)             | The procedure signalled `failure`. Slot 0 holds the message string.               |
| `CLU_FIRST_SIGNAL` (2) and up | The procedure signalled one of its declared exceptions. Value `k` is in slot `k`. |

Declared exception numbers start at `CLU_FIRST_SIGNAL` and follow the byte order of the lowercase
exception names, not the order in the signals clause. For `signals (zero, negative(int))`,
`negative` is 2 and `zero` is 3. `exceptions.md` explains why.

A native procedure writes every slot its status implies, and no others. The caller gives the outcome
buffer enough slots for the largest of three counts: one, the number of results, and the most values
that any declared exception carries. Those writes always fit. The outcome buffer's contents on entry
are undefined.

If a native procedure returns any other status, the caller treats it as a bug and aborts, as it does
for every call.

### `failure`

`clu_fail` stores a message in slot 0 and returns `CLU_FAILURE`:

```c
clu_status clu_fail(clu_slot *out, clu_string *message);
```

If `message` is null, `clu_fail` stores `"out of memory"` instead. libcluck builds that string when
the program starts, so `clu_fail` allocates nothing and works when the heap is full. If
`clu_string_new` can't allocate the message, it returns null, and `clu_fail` turns that into an
out-of-memory failure:

```c
return clu_fail(out, clu_string_new(text, strlen(text)));
```

CLU code can catch a native `failure` like any other. That includes running out of memory inside
native code.

### Panics

```c
void clu_panic(const char *message);
```

`clu_panic` flushes stdout, prints `cluck: native panic: <message>` on stderr and aborts. CLU code
can't catch it. Use it only for a broken invariant, such as corrupt native state. Report everything
a caller can cause or recover from as a signal. `message` is a NUL-terminated C string.

## Strings

A `clu_string` is opaque. libcluck defines its layout and may change it.

```c
size_t clu_string_size(const clu_string *string);
const uint8_t *clu_string_bytes(const clu_string *string);
clu_string *clu_string_new(const void *bytes, size_t size);
clu_status clu_string_cstr(clu_slot *out, const clu_string *string, const char **cstr);
```

A string is a sequence of `clu_string_size` bytes. It may contain any byte, including NUL, and its
bytes do not need to be valid UTF-8. A `char` is one of those bytes.

`clu_string_bytes` returns a pointer to the string's bytes, which are not NUL-terminated. The
pointer stays valid while the string is reachable. Never write through it. For an empty string, the
pointer may be null.

`clu_string_new` copies `size` bytes into a new string. `bytes` may be null when `size` is 0. It
returns null if the collector can't allocate the string, or if `size` is too large for a CLU string.

`clu_string_cstr` is for C APIs that take a NUL-terminated string. It makes a NUL-terminated copy,
stores it in `*cstr`, and returns `CLU_NORMAL`. A C string can't hold a NUL byte, so if the string
contains one, `clu_string_cstr` signals `failure("string contains a NUL byte")`. It may also signal
`failure("out of memory")`. On failure it writes slot 0. Call it before writing any results, and
return its status if it fails:

```c
const char *path;
clu_status status = clu_string_cstr(out, name, &path);
if (status != CLU_NORMAL)
    return status;
```

The copy is garbage-collected, like the string. It stays valid while the native procedure holds the
pointer in a local variable. If a C library keeps the pointer after the call returns, the library
must copy it.

## Keeping values alive

The collector finds live objects by scanning the stack, registers and the garbage-collected heap.
CLU values in arguments, local variables and the outcome buffer stay alive with no extra work.

### Collected memory

```c
void *clu_alloc(size_t size);
```

`clu_alloc` allocates `size` bytes from the collector, filled with zeros, and aligned for any C
object type, as memory from `malloc` is. It returns null if the collector can't allocate them. The
collector scans this memory, so a CLU value stored in it stays alive for as long as the memory does.
The memory stays alive while the collector can reach it, and the collector frees it after that.
Never free it yourself.

Use `clu_alloc` for a foreign object's payload and for scratch space that would otherwise need a
`free` on every error path. Never give `clu_alloc` memory to a C library that keeps the pointer
after the call returns, such as a SQLite blob bound with `SQLITE_STATIC` or a pixel buffer that SDL
keeps. The collector can't see the library's copy of the pointer, so it frees the memory while the
library still uses it.

### Roots

The collector does not scan memory from `malloc`, or memory that a C library owns, such as SQLite's
user data pointers or SDL's user events. If the only reference to a CLU value is in that memory, the
collector may free it while native code still uses it. To keep a value in such memory, root it:

```c
clu_root *clu_root_new(const void *value);
void *clu_root_get(const clu_root *root);
void clu_root_free(clu_root *root);
```

`clu_root_new` keeps `value` alive until `clu_root_free` frees the root. `value` is a string, a
foreign object or memory from `clu_alloc`. If `value` is null, `clu_root_new` panics. It returns
null if allocation fails. Store the `clu_root *` wherever the C library needs it, and use
`clu_root_get` to recover the value. A root that is never freed keeps its value alive for the rest
of the program. `clu_root_free(NULL)` does nothing. Using a root after `clu_root_free`, or freeing
it twice, is undefined behavior.

Rooting a value is only for memory the collector doesn't scan. Don't root values held in local
variables.

## Foreign objects

A foreign object wraps native state, such as a database connection, as a CLU value. The interface
declares the CLU type, and the native library describes it with a `clu_foreign_type`:

```c
typedef struct clu_foreign_type {
    const char *name;
    void (*destroy)(void *payload);
} clu_foreign_type;

clu_foreign *clu_foreign_new(const clu_foreign_type *type, void *payload);
void *clu_foreign_payload(const clu_foreign *object, const clu_foreign_type *type);
```

A `clu_foreign_type` has static lifetime, and its address identifies the type. `name` is a
NUL-terminated string for diagnostics.

`clu_foreign_new` makes a foreign object holding `payload`. If `type` or `payload` is null, it
panics. It returns null if it can't allocate, and the caller still owns the payload. When
`clu_foreign_new` succeeds, the foreign object owns the payload.

The payload comes from `clu_alloc` or from `malloc`. A payload from `clu_alloc` can hold CLU values
directly, and the collector frees it with its foreign object, so `destroy` must not free it. A
payload from `malloc` needs a root for each CLU value it holds, and `destroy` frees it.

`clu_foreign_payload` returns the payload of an object of type `type`. If the object has another
type, `clu_foreign_payload` panics and names both types. If the interface is accurate, the CLU type
system prevents a mismatch, so a mismatch means the interface is wrong. Checking stops a wrong
interface from causing memory corruption.

After the object becomes unreachable, the collector calls `destroy` at most once. `destroy` may be
null if the payload needs no cleanup. The collector does not guarantee when `destroy` runs, or that
it runs before the program exits. It can run during any allocation, including one inside a native
procedure of the same library. A type that holds a resource, such as a file or a connection, should
also provide an explicit `close` operation. `close` releases the resource and leaves the payload in
a closed state. `destroy` handles both states.

`destroy` must not signal or call CLU code. The only ABI function it may call is `clu_root_free`.

If a payload refers to its own foreign object, directly or through other values, the object stays
alive forever, and `destroy` never runs.

## Threads

A cluck program runs CLU code on one thread. A native procedure may call the `clu_*` functions and
use CLU values only on the thread that called it. A thread that a C library starts, such as an audio
callback thread, must not use CLU values or call any `clu_*` function.

## Example

This example library provides `env_get` and an append-only log file. The comments show the CLU types
that the interface would declare.

```c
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
        const char *reason = strerror(errno);
        clu_string *message = clu_string_new(reason, strlen(reason));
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
```

The payload comes from `clu_alloc`, so `destroy` only closes the file, and the collector frees the
payload with its foreign object.

## What the compiler does

When the compiler supports native procedures, it:

1. calls a native procedure like a libcluck function, with an outcome buffer and a switch on the
   status, and numbers the declared exceptions by name;
2. declares each `uint8_t` parameter `zeroext`, as it does for libcluck, passes a `bool` as 0 or 1,
   and passes a `null` as 0;
3. reads a `bool` from a slot as nonzero or zero, so a byte other than 0 or 1 can't produce an
   invalid `i1`;
4. checks every `real` it reads from a native call's slots, and aborts if the value isn't zero or a
   normal finite number, because libcluck's `real` operations rely on that;
5. reads only the slots that the returned status implies.

## What libcluck does

libcluck:

1. defines every function in `clu/abi.h` with C linkage, and lets no C++ exception escape;
2. allocates strings and C string copies with `GC_MALLOC_ATOMIC`, and `clu_alloc` memory and foreign
   objects with `GC_MALLOC`, because both can hold CLU values;
3. registers each foreign object's `destroy` with `GC_register_finalizer`, whose ordering runs
   `destroy` before the destroy of any foreign object the payload refers to;
4. allocates roots with `GC_MALLOC_UNCOLLECTABLE`, so the collector scans them but never frees them,
   and frees them with `GC_FREE`;
5. uses the out-of-memory message that `CLU_RT_init` builds for `clu_fail(out, NULL)` and every
   allocation failure, so failing allocates nothing;
6. takes `clu_slot` and the status numbers from `clu/abi.h`, so libcluck and native code use the
   same definitions.

## Rejected alternatives

**Opaque handles, a call frame and a host function table.** An earlier draft passed every value as a
64-bit handle in a `clu_call_v1` frame, called the runtime through a table of function pointers, and
kept values alive with `retain` and `release`. That design suits a runtime with a moving collector
or a handle table. cluck has neither. Compiled code would have needed a wrapper for every native
call to wrap and unwrap each value, map signal names to status numbers, and check each result. Every
native library would have needed to track `retain` and `release` calls. Its UTF-8 strings and
Unicode characters also didn't match cluck's byte strings and one-byte `char`.

**Exposing the string layout.** Compiled code and libcluck share the layout of a string, but native
code calls `clu_string_size` and `clu_string_bytes`. Each access costs a function call, and this
lets libcluck change the layout without breaking any native library.
