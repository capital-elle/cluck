# The native ABI

This is how a C library provides CLU procedures and iterators to a cluck program. Compiled code
calls ordinary native routines directly. [Generic native routines](#generic-native-routines)
use the shared body convention from [Type Parameters in cluck](type-parameters.md). Both use
the same [outcome buffer](exceptions.md) and [iterator body](iterators.md).

`include/clu/abi.h` declares the C side. Native code includes it as:

```c
#include <clu/abi.h>
```

Today libcluck implements the base API in `runtime/src/native_abi.cpp`. The interface syntax,
`cluck native` command, generic API and callbacks below are the design for the compiler and
runtime. They aren't available in the current toolchain.

## Scope

The ABI is for cluck on Linux and macOS, with gcc or clang. A native library is linked statically
into the program, alongside libcluck. The ABI relies on cluck's non-moving garbage collector, so it
does not work with other CLU implementations. That is deliberate. The ABI matches cluck so native
code and compiled code share one convention.

Cluck supports one ABI version at a time. When the proposed `CLU_ABI_VERSION` changes,
rebuild libcluck and all compiled CLU objects, regenerate native headers and binding objects,
and recompile every native C implementation against the matching headers. This includes
ordinary native routines without generated bindings. Their C symbols carry no fingerprint,
so a stale object can still link. There is no runtime version negotiation.

Native code can forward an array as an opaque value of type `t`. Direct access to arrays and
byte buffers, loading a library at run time and calling CLU from multiple threads remain
outside this interface. CLU code chooses the actual parameters and supplies the routine values.
C cannot construct a new instantiation or routine value.

## Declaring a native routine

In a `.spc` file, put `native` and a quoted C name after the signature, including any `signals`
and `where` clauses, just before `end`. The native declaration replaces the body. For example,
the [file library](#example) could declare its open operation like this.

```clu
log_file = foreign

log_open = proc (path: string) returns (log_file) signals (cant_open(string))
    native "log_open"
end log_open
```

`native` and `foreign` are contextual in specifications. Ordinary CLU identifiers keep their
meaning. A foreign declaration introduces a nominal type in the module's namespace. Two names
remain distinct even if their C payloads have identical layouts. The library uses one static
`clu_foreign_type` per declaration for the [payload check](#foreign-objects).

The compiler resolves the CLU name like any other specification. It preserves the exact case
of the C name and requires a portable ASCII C identifier. Reject reserved `CLU_` and `clu_`
prefixes, conflicting bindings, duplicate providers, and native declarations with CLU bodies.
Keep the declaration in scope when compiling callers. Supply native object files to `cluck link`
or static archives through `--library`. A normal compilation of a `.spc` file emits no object.

## A native procedure

An ordinary native procedure is a C function with external linkage:

```c
clu_status name(clu_slot *out, <arguments>);
```

Arguments follow `out`, the outcome buffer, in the order of the CLU parameters. This table shows the
C argument type and `clu_slot` member for each CLU type:

| CLU type               | C argument            | Slot member | Value                                                       |
| ---------------------- | --------------------- | ----------- | ----------------------------------------------------------- |
| `int`                  | `int64_t`             | `i`         | The integer.                                                |
| `real`                 | `double`              | `r`         | Zero of either sign, or a normal finite number.             |
| `bool`                 | `uint8_t`             | `b`         | 0 or 1.                                                     |
| `char`                 | `uint8_t`             | `b`         | The character's byte, 0 to 255.                             |
| `null`                 | `uint8_t`             | `b`         | 0. It carries no information.                               |
| `string`               | `const clu_string *`  | `p`         | A CLU string. It is never null.                             |
| `any`                  | `const clu_any *`     | `p`         | Proposed. A non-null pointer to an immutable box.           |
| a foreign type         | `clu_foreign *`       | `p`         | A foreign object, described below. It is never null.        |
| `proctype`, `itertype` | `const clu_routine *` | `p`         | Proposed. A [callback](#calling-clu-from-c) record.         |

The current `include/clu/abi.h` declares neither `clu_any` nor `clu_routine`.

`clu_slot` is the same union that compiled code uses:

```c
typedef union clu_slot {
    int64_t i;
    double r;
    uint8_t b;
    void *p;
} clu_slot;
```

The `p` member of `clu_slot` is not `const`, so a native procedure that returns a string,
routine or `any` argument casts `const` away. Native code must never write through these pointers.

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

## A native iterator

An ordinary native iterator is a C function with external linkage:

```c
clu_status name(clu_slot *out, clu_body body, void *env, <arguments>);
```

`iterators.md` describes how compiled code runs iterators. The compiler turns the loop body of a
`for` statement into a body function, and the iterator calls that function once for each item it
yields. The interface declares a native iterator's CLU name, CLU type and C symbol, as it does for a
native procedure. Native iterators follow the same symbol rules and argument type table as native
procedures.

`clu/abi.h` declares the body function's type and its two return values:

```c
typedef uint32_t (*clu_body)(void *env, const clu_slot *values);

#define CLU_NEXT UINT32_C(0)
#define CLU_STOP UINT32_C(1)
```

To yield an item, the iterator stores the item's values in an array of `clu_slot`, one slot per
value in the order of the `yields` clause. Each slot uses the same union member and value rules as a
procedure result. The iterator then calls `body(env, values)` with the `env` it received. For an
item with no values, `values` may be null. The body function reads the slots before it returns, so
the iterator can reuse the array for the next item.

When the body function returns `CLU_NEXT`, the iterator continues to its next item. When the body
function returns `CLU_STOP`, the iterator must not call the body function again. It releases what it
holds and returns `CLU_NORMAL` without writing to `out`. When the iterator has no more items, it
also returns `CLU_NORMAL` and writes nothing to `out`. An iterator has no results.

An iterator signals the way a native procedure does. It calls `clu_fail` for `failure`, or writes a
declared exception's values to `out` and returns that exception's status. Declared exceptions use
the same name-ordered numbering as native procedures. The caller sizes `out` for at least one slot
and for the most values any declared exception carries. An iterator may signal before its first item
or between items, and it must never signal after the body function returns `CLU_STOP`.

The body function always returns. Nothing in the loop body unwinds through native code, so the
iterator can always release its resources after a call to the body function. A transfer that stays
inside the loop body, such as an exception caught by a handler inside the body or a `break` out of a
`while` loop inside the body, ends with the body function returning `CLU_NEXT`, and the iterator
keeps running. Only a transfer that leaves the `for` statement's loop body reaches the iterator as
`CLU_STOP`. That includes a `break` of the `for` statement itself, a `return`, a `signal`, an `exit`
to a handler outside the loop, and an exception caught outside the loop.

The iterator must call the body function only while its own call is running, and only on the thread
that called the iterator. It must not store `body` or `env` anywhere that outlives its call.

The loop body can run any CLU code. That includes another call of the same native iterator, as in
nested `for` statements, and any other function of the same library. Keep an iterator's state in
local variables or in memory that belongs to the call, never in static variables.

The loop body can also call any operation on the iterator's arguments, including one that changes or
closes a foreign object, such as `log_close` in the example below. After each call to the body
function, the iterator must re-read any state that such an operation can change. It must not hold a
pointer into memory that the loop body can free or move.

CLU values in the iterator's local variables, including the item's slots, stay alive across calls to
the body function because the collector scans the stack.

## Generic native routines

Suppose a C library implements [`max[t]`](type-parameters.md#example). Its author knows the
two arguments have the same type and that the type has an `lt` operation. Only the CLU caller
knows which type and which `lt`. The compiler connects them using this specification in
`demo.spc`.

```clu
max = proc [t: type] (a, b: t) returns (t)
    where t has lt: proctype (t, t) returns (bool)
    native "demo_max"
end max
```

Cluck checks the signature, actual parameters and restrictions exactly as for a CLU definition.
It cannot check the C body. The generated header gives the author names for the operations the
signature promises. There is no lookup by string at run time.

### Building the binding

The proposed build for a library with C source `impl.c` and a CLU client `main.clu` is

```sh
cluck native demo.spc
cc -Iinclude -c impl.c -o impl.o
cluck compile main.clu demo.spc
cluck link main.clu.o demo.o impl.o --runtime-dir runtime/build -o main
```

Only `cluck native` emits `demo.h` and `demo.o`. The library builds them once for the target.
Include `demo.h` in `impl.c`. It includes `<clu/abi.h>` and declares the C functions with C linkage.
The library can ship the two objects together in one archive. Clients need the specification
and the library. They need neither the C source nor a list of permitted instantiations.

The binding object defines the shared CLU entry and callback helpers. Require a binding for a
generic routine, a native cluster and any native routine whose signature uses routine values.
Ordinary scalar and foreign calls such as `log_open` still call their C symbols directly.
The generated header checks `CLU_ABI_VERSION` from `clu/abi.h` at compile time. For bindings it
maps the source name to a symbol such as `demo_max_clu_a1b2c3d4e5f60718` with a macro. The
object calls that exact symbol. Include the native binding kind, case-sensitive C name and ABI
version in the [interface fingerprint](type-parameters.md#symbols-interning-and-own-storage).
Use the fingerprint on the CLU entry and generated helpers too. A stale caller, binding object
or C implementation then fails to link. Reject collisions among exported C names and generated
identifiers. Keep all generated names out of the CLU namespace.

An unparameterized routine can need a binding because it takes a callback or belongs to a
native cluster. Direct calls still use the typed C symbol with its fingerprint and omit
`inst`. The binding object exports one fingerprinted `{adapter, null}` record for use as a
routine value or required operation. The adapter calls the same C symbol. All clients use
that record, so routine identity survives separate compilation.

### What the C function receives

These are additions to `clu/abi.h` and declarations generated in `demo.h` for the example.

```c
/* clu/abi.h */
typedef uint64_t clu_word;
typedef struct clu_instance clu_instance;
typedef struct clu_type clu_type;
typedef struct clu_routine clu_routine;
typedef struct clu_any clu_any;

clu_word clu_load_word(const clu_slot *slot, const clu_type *type);
void clu_store_word(clu_slot *slot, const clu_type *type, clu_word value);

/* demo.h */
clu_status demo_max(clu_slot *out, const clu_instance *inst, clu_word a, clu_word b);
const clu_type *demo_max_type_t(const clu_instance *inst);
enum { demo_max_call_t_lt_out_slots = 1 };
clu_status demo_max_call_t_lt(clu_slot *out, const clu_instance *inst,
                              clu_word a, clu_word b);
```

A procedure receives `inst` right after `out`. An iterator takes `out, body, env, inst`, in that
order. The instance is non-null whenever the routine or its enclosing cluster takes parameters.
Ordinary C entries omit it. The CLU side of a generic binding takes one word per argument.
On the C side a bare type parameter uses `clu_word`. Concrete arguments keep their ordinary
C types. For example, a generic iterator over `n` copies of `x: t` receives `int64_t n` and
`clu_word x`. The generated entry decodes concrete arguments and applies the same byte extension
rules as an ordinary native call.

A word holds integer bits, the bits of a double, a zero-extended byte, a pointer encoded through
`uintptr_t`, or an opaque cluster word. C can pass a value of `t` on, save it, or submit it to
an operation declared for `t`. It must preserve the bits and the type. Comparing the bits cannot
implement `t$equal`. Use `clu_load_word` and `clu_store_word` for results, signal payloads and
yielded values of type `t`. They use the descriptor to read or write just the defined bytes
of a slot, zero-extend a byte on load, and preserve all eight bytes of a cluster value. They
never allocate. Never read the high seven bytes of a byte slot.

The generator emits a type accessor for each type formal and a typed constant accessor for
each constant formal. For example, `demo_next_const_n(inst)` returns `int64_t` for `n: int`.
A string constant is a borrowed `const clu_string *`, including any embedded zero bytes.
These accessors and the operation helpers use the compiler's canonical positions, including
inherited requirements. Link symbols use positions, so changing a formal's spelling only
changes its source alias. For requirements with the same name and different constant arguments,
append the canonical slot number to distinguish the helpers. If two aliases still coincide,
as with `t_a$b` and `t$a_b`, diagnose both declarations and ask the author to rename a formal.

An argument of type `t` can carry any legal actual type, including an array or a CLU cluster.
C can forward it without knowing its representation. Directly naming a constructed type in a C
signature requires an ABI mapping. Reject unmapped positions when checking the specification.
The word API grants no access to the contents of an array.

For an explicit [`any` parameter](type-parameters.md#type-inclusion-and-any) the CLU caller
boxes the value before entering C. If a bare `t` stands for `any`, its word already contains
that box pointer. In either case C can keep the box alive, return it or pass it on unchanged.
To extract a `t`, declare a callback of type
`proctype (any) returns (t) signals (wrong_type)` and have the CLU caller pass `force[t]`.
The generated helper takes the box pointer and returns the result at the width of `t`.
A mismatch returns the callback's `wrong_type` status without writing any payload. C cannot
construct a box from raw bits or inspect the descriptor inside it.

### Calling CLU from C

For each `where` operation and each routine-valued argument the compiler emits a helper with
the exact call signature. For example, `demo_max_call_t_lt` selects the required routine through
`inst`. For a parameter `f: proctype(t) returns (t)` of a generic `demo_apply`, the header declares

```c
clu_status demo_apply_call_f(clu_slot *out, const clu_instance *inst,
                             const clu_routine *f, clu_word x);
```

The C caller supplies `f` as received. The helper uses the outer instance for the signature
and loads the target's own entry and instance from `f` for the call. The latter may be null for
an ordinary target. The helper encodes concrete arguments and makes a fixed-arity indirect
call. No C code casts a function pointer or constructs a routine record. A routine value may
also be returned unchanged in slot member `p`. A callback must match the full declared routine
type, including the actual types and signals. Native code is trusted to obey that contract.

For an iterator callback insert `clu_body body, void *env` after `out`. Supply a synchronous body
and handle [stops](iterators.md#native-iterators) in its environment. Generated helpers also
cover ordinary native callers, which omit the outer `inst`. Run callbacks only on the active
CLU thread, never in a finalizer. A callback can re-enter the same native routine. Re-read
mutable state after it returns, including any storage a callback can move or close. Never use
`longjmp` or unwind a C++ exception across this boundary.

Allocate a separate `clu_slot` array of the helper's generated `_out_slots` count. The compiler
computes this count from the callback's results and signals, including one slot for failure.
An iterator's yielded slots belong to its body call. The helper checks the returned status
and requires a non-null message for `CLU_FAILURE`. Read only the slots that status defines.

- On `CLU_NORMAL`, consume the results.
- On `CLU_FAILURE`, handle the failure or call `clu_fail(out, tmp[0].p)` and return its status.
  In C++ cast the pointer to `clu_string *` first.
- For each declared signal the header supplies a named status constant and its payload types.
  Handle it locally or copy its payload into the outer buffer and return the outer declaration's
  number for that signal. [Signal numbers](exceptions.md#native-procedures) depend on the whole
  signature. For an unhandled signal, report `failure("unhandled exception: <name>")` through
  `clu_fail`. Do not pass an arbitrary status through.

### Checking the boundary

The proposed native call paths must all check the same values. For a result or signal,
check the status first and validate the slots it defines before dispatching to a handler
or forwarding the outcome. For a yield, check the item before running the loop
body. For a callback, check the arguments before entering CLU. Use the actual type descriptor
for a bare formal. Normalize booleans and abort on invalid reals, undeclared statuses or a
null pointer where the type requires an object. This includes strings, failure messages,
`any` boxes, routine records, foreign objects and native cluster values. A CLU cluster with
a private representation can legitimately encode zero in its word. These checks cannot
make forged pointers safe.

For example, if `env_get` returns `CLU_NORMAL` with a null string, both a direct call and a
call through a procedure value abort. If it returns `ENV_NOT_FOUND`, the caller reads no
slots. Calling `clu_fail(out, NULL)` is valid because the helper stores a non-null message.

Direct and indirect calls to a generic native routine use the same checked entry. An ordinary
native routine used as a value or required operation gets the same checks in its word adapter,
including the iterator body check. The canonical routine record names that entry. The compiler
can use a typed libcluck function internally, for example by passing an element width and a
copy routine to an array operation. It supplies the same information from the instance when
the operation is used as a value.

### Native clusters and persistent state

In a native cluster specification omit `rep` and give every exported operation a `native`
clause. Reject `cvt` because there is no CLU representation type. Use the abstract type in
the signature. Reject mixed CLU and C bodies in a cluster. The binding object defines the cluster's
instance function for a parameterized cluster. An operation gets the cluster's parameters
through its own instance, even when it has no parameters of its own. A native cluster value
is a `clu_foreign *` on the C side and a full cluster word on the CLU side. The mapping also
applies when a separate native routine names a native cluster type such as `box[int]`.
Taking a `box[int]` argument alone does not give that routine an instance. One static foreign
descriptor checks the cluster declaration. Cluck distinguishes its actual parameters and C must
keep each value with the correct instance.

```c
const clu_instance *clu_instance_cluster(const clu_instance *inst);
void *clu_instance_state(const clu_instance *inst, size_t bytes);
```

Use `clu_instance_state(inst, sizeof(struct counters))` for a routine's persistent counters.
For state shared among operations of a parameterized cluster, pass the enclosing instance from
`clu_instance_cluster(inst)`. That accessor returns null without a parameterized owner. A
nonparameterized cluster has one set of shared variables, which its C implementation can keep
in file scope.

On the first request for a positive size, libcluck allocates a zeroed, aligned, GC-scanned
block and attaches it to that instance. Keep this pointer separate from compiler caches.
Subsequent calls for that instance return the same block. The library must agree on one layout
per owner. A size mismatch, zero size or null owner is a panic. Allocation failure returns
`NULL` and leaves the block unallocated for retry. Return `clu_fail(out, NULL)` in that case.
Taking a routine value runs no initialization. If initialization calls back into CLU, mark the
block as started before the call and track which fields have been assigned. A recursive call
that reads an unset field must signal `failure("uninitialized variable")`.

Instances, type descriptors, canonical routine records and attached state live until program
exit. Never free them. Release external resources explicitly. Use [collected memory](#collected-memory)
for saved generic words. To keep one in unscanned memory, store it in a `clu_alloc` block and
root that block. An arbitrary word can be zero or an integer, so it cannot itself be a root.
Never save `out`, a callback's scratch buffer, `body` or `env` beyond the call.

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

The copy is garbage-collected, like the string. It stays valid while the native procedure or
iterator holds the pointer in a local variable. If a C library keeps the pointer after the call
returns, the library must copy it.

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

`clu_root_new` keeps `value` alive until `clu_root_free` frees the root. The base ABI accepts
a string, a foreign object or memory from `clu_alloc`. The generic ABI also accepts a
`const clu_any *`. The collector traces the box's contents. Treat a recovered box as immutable
even though `clu_root_get` returns `void *`. If `value` is null, `clu_root_new` panics. It returns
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
procedure or iterator of the same library. A type that holds a resource, such as a file or a
connection, should also provide an explicit `close` operation. `close` releases the resource and
leaves the payload in a closed state. `destroy` handles both states.

`destroy` must not signal or call CLU code. The only ABI function it may call is `clu_root_free`.

If a payload refers to its own foreign object, directly or through other values, the object stays
alive forever, and `destroy` never runs.

## Threads

A cluck program runs CLU code on one thread. A native procedure or iterator may call the `clu_*`
functions and use CLU values only on the thread that called it. A thread that a C library starts,
such as an audio callback thread, must not use CLU values or call any `clu_*` function.

## Example

This example library provides `env_get`, an append-only log file and an iterator over a file's
contents. The comments show the CLU types that the interface would declare.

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
```

The payload comes from `clu_alloc`, so `destroy` only closes the file, and the collector frees the
payload with its foreign object.

`file_chunks` opens the file before it yields anything, so it can still signal `cant_open`. It reads
the file in chunks of up to 4096 bytes and yields each chunk as a string. When a read fails,
`file_chunks` signals `failure` without yielding the bytes that the failing `fread` call returned,
so a loop body can get `failure` before it sees those bytes. It closes the file on every path,
whether it runs out of data, the body function returns `CLU_STOP`, or it signals `failure`.

`errno_message` copies `strerror`'s text into a local array before it allocates the CLU string. On
some C libraries, such as macOS's, `strerror` builds every message in one shared buffer, so a
foreign object's `destroy` callback that runs during allocation and calls `strerror` would overwrite
the text before `clu_string_new` copies it.

## What the compiler does

For ordinary direct calls the compiler performs the checks below at the call site. For
[generic bindings](#checking-the-boundary) and indirect calls it performs them in the entry
or adapter, where the target is known. In both cases the compiler

1. calls a native procedure like a libcluck function, with an outcome buffer and a switch on the
   status, and numbers the declared exceptions by name;
2. declares each `uint8_t` parameter `zeroext`, as it does for libcluck, passes a `bool` as 0 or 1,
   and passes a `null` as 0;
3. reads a `bool` from a slot as nonzero or zero, so a byte other than 0 or 1 can't produce an
   invalid `i1`;
4. checks every `real` it reads from a native call's slots, and aborts if the value isn't zero or a
   normal finite number, because libcluck's `real` operations rely on that;
5. reads only the slots that the returned status implies and aborts on a null pointer in
   any slot that requires a non-null value, including the message for `CLU_FAILURE`.

For a native iterator, the compiler passes a body function and environment after the outcome
buffer. The body function applies the same value checks to each item before forwarding it
and returns the caller's `CLU_NEXT` or `CLU_STOP` unchanged.

## What libcluck does

libcluck:

1. defines every function in `clu/abi.h` with C linkage, and lets no C++ exception escape;
2. allocates strings and C string copies with `GC_MALLOC_ATOMIC`, and `clu_alloc` memory and foreign
   objects with `GC_MALLOC`, because both can hold CLU values;
3. registers each foreign object's `destroy` with `GC_register_finalizer`, whose ordering runs
   `destroy` before the destroy of any foreign object the payload refers to;
4. allocates roots with `GC_MALLOC_UNCOLLECTABLE`, so the collector scans them but never frees them,
   and frees them with `GC_FREE`;
5. uses the out-of-memory message that `CLU_RT_init_v2` builds for `clu_fail(out, NULL)` and every
   allocation failure, so failing allocates nothing;
6. takes `clu_slot`, the status numbers, `clu_body`, `CLU_NEXT` and `CLU_STOP` from `clu/abi.h`, so
   libcluck's built-in procedures and iterators share one definition with native code.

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
