# How exceptions are compiled

This is the design for CLU exceptions in cluck. It covers how a routine reports a signal to its
caller, how code generation compiles handlers, what happens to an unhandled exception, and how
libcluck and native modules fit in.

Section numbers refer to the CLU reference manual in `clu_docs/`.

## What the manual requires

Chapter 12 of the manual defines exceptions. These rules shape the design:

1. A signal goes only to the immediate caller. When a routine signals, its activation ends, and
   the call in the caller "raises" the exception (§12).
2. Handlers attach to statements. Control transfers to the innermost handler for that name on an
   enclosing statement. After the handler runs, execution continues after that statement (§12.2).
3. An `others` handler catches every name that the other handlers in its list don't catch. Its
   optional string variable gets the exception name in lowercase (§12.2).
4. An exception raised inside a handler can't be caught by any handler attached to the same
   statement. Only a handler inside that handler's body, or one outside the whole `except`
   statement, can catch it (§12.2).
5. Every routine can signal `failure` with one string, even though no signals clause lists it
   (§12).
6. Every routine body behaves as if it were wrapped like this (§12.2):

   ```clu
   begin routine_body end
       except when failure (s: string): signal failure(s)
              others (s: string): signal failure("unhandled exception: " || s)
       end
   ```

7. A procedure with results that reaches the end of its body signals `failure("no return values")`
   (§13.1).
8. `exit name(...)` raises the exception in the current routine. Only an explicit `when` handler
   in the same routine can catch it (§12.4).

Because a signal never travels more than one call (rule 1), and the caller knows every name the
callee can signal at compile time, the compiler can pick the target handler for every possible
signal at every call site. There is no handler search or stack unwinding at run time.

## Decisions

| Question | Decision |
|---|---|
| How a routine reports normal return or a signal | It returns a status number. |
| Where results and signal values go | Into a buffer that the caller passes in. |
| How names become numbers | 0 is normal, 1 is `failure`, and the declared signals follow in name order. |
| How libcluck signals | The same way as compiled CLU. |
| An uncaught `failure` in `start_up` | Flush stdout, print `failure: <message>` on stderr, exit with status 1. |
| Out of memory | `failure("out of memory")`, with a message string built at start-up. Inside native code it is an ABI panic instead. |
| A status the callee isn't allowed to return | A compiler or runtime bug. Print a message and abort. |

## The calling convention

Every compiled CLU routine and every libcluck function behind a CLU operation has this signature:

```llvm
define i32 @name(ptr %out, <the routine's arguments>)
```

The `i32` result is the status. `%out` points to the outcome buffer, which the caller owns.

Today a compiled routine's symbol is its bare CLU name, so a proc named `pow` or `write` replaces
the C library function of that name. Because the calling convention change updates every routine's
signature and every IR snapshot, it also switches to a non-colliding symbol naming scheme for
declarations, definitions, calls across object files, and the `main` shim. The IR in this document
keeps bare names such as `@signaller` so it's easier to read.

The convention also changes the signature of every libcluck function behind a CLU operation, but
not its name. If the compiler and libcluck come from different commits, the program still links,
and a callee writes through an argument it mistakes for the buffer pointer. libcluck lives in the
compiler repository, in `runtime/`, so both sides are built and tested together, and the calling
convention change updates both at once.

### Status numbers

| Status | Meaning |
|---|---|
| 0 | The routine returned normally. Its results are in the buffer. |
| 1 | The routine signalled `failure`. Slot 0 holds the message string. |
| 2 and up | The routine signalled one of its declared exceptions. Its values are in the buffer. |

Declared exceptions are numbered starting at 2 in byte order of their names. The lexer lowercases
identifiers, so this is ASCII order of lowercase names. For `signals (zero, negative(int))`,
`negative` is 2 and `zero` is 3.

The compiler sorts signal names because the order in a signals clause doesn't matter (§7.14). The
manual says `proctype (string, int, int) returns (string) signals (bounds, negative_size)` and the
same type with `signals (negative_size, bounds)` are the same type. A procedure value of that type
could hold a procedure declared either way. If the numbers followed the header, caller and callee
could disagree. With sorted names, equal types always assign the same numbers.

On the C side, statuses have type `uint32_t`, which matches `clu_status` in `include/clu/abi.h`.

### The outcome buffer

The buffer is an array of 8-byte slots. A routine that returns normally writes result `k` into
slot `k`, and a routine that signals writes the signal's value `k` into slot `k`. Because a
routine either returns or signals, never both, one buffer handles both cases.

Each slot is 8 bytes and 8-byte aligned. The writer stores each value at the start of its slot, as
this LLVM type: an `i64` for `int`, a `double` for `real`, an `i8` for `bool`, `null` and `char`,
and a `ptr` for `string`, `array` and `stream`. Narrower values leave the rest of the slot
undefined, so the reader loads only that width.

Every CLU type must fit in one slot. That includes the types cluck doesn't have yet, such as
`any`, `oneof`, records and procedure values, so a value bigger than 8 bytes is a pointer.

`bool` and `null` are `i1` in registers, but a slot holds them as `i8`. The writer widens `i1`
with `zext`, and the reader converts the byte back to `i1` with `icmp ne i8 %b, 0`. LLVM only
defines an `i1` load from memory written by an `i1` store, and C never emits one, so the reader
never loads an `i1` from a slot. In C, each slot is this union:

```c
typedef union clu_slot {
    int64_t i;    /* int */
    double r;     /* real */
    uint8_t b;    /* bool, null and char. A bool is exactly 0 or 1. */
    void *p;      /* string, array, stream */
} clu_slot;
```

A routine that makes at least one call under this convention allocates one buffer as `[N x i64]` in
its entry block via `build_entry_alloca`, and every call in the routine shares it. A routine that
makes no such calls has no buffer, like `signaller` in the worked example. Over all of those calls,
`N` is the largest of:

- 1, for `failure`'s message;
- the callee's number of results;
- the maximum number of values carried by any of the callee's declared signals.

The compiler knows all three counts at compile time from the callee's signature, the built-in
operation table, or the procedure type. Code generation works out `N` in a pass over the desugared
body, the same tree it compiles. That way the pass sees calls that desugaring adds, such as the
`array$create` and `addh` calls an array literal turns into.

Sharing one buffer is safe because the caller reads it straight after each call, before any other
call can run. A buffer for each call would make the stack frame grow with the number of calls. An
array literal makes one `array$addh` call per element, so a literal with 100,000 elements would
reserve 800 KB of stack.

The buffer is on the stack, and the garbage collector scans the stack, so any string or array in a
slot stays alive. Generated code never allocates CLU objects for passing results or signals. Every
message the compiler generates is a constant string literal.

### What the callee does

- `return (e1, ..., en)` evaluates all expressions from left to right, then stores the results in
  slots 0 to `n - 1` and returns 0.
- `signal name(e1, ..., en)` evaluates the expressions in the same way, stores them in slots 0 to
  `n - 1`, and returns the status number for `name`. A `signal` statement never transfers to a
  handler in its own routine.
- `signal failure(s)` stores `s` in slot 0 and returns 1.
- Reaching the end of a procedure that has results stores the constant string `"no return values"`
  in slot 0 and returns 1. Today a procedure that reaches its end without returning its results
  returns zeros instead. Reaching the end of a procedure without results returns 0. This rule is
  for procedures only. An iterator that reaches its end has simply finished.

A value only has to be of a type *included* in the declared type (§9.1, §12.1). Before a value
goes into a slot, the callee converts it to the declared result or signal type. With
`signals (value(any))`, `signal value(3)` stores an `any` holding the int 3, not a bare `i64`.
The `any` type work defines that representation and conversion. Until `any` exists, included means
equal.

The callee writes only the slots implied by its return status, and the caller reads only those
slots.

Any of the expressions can itself raise an exception. Deferring all stores until every expression
finishes ensures an exception never leaves a half-written set of results in the buffer.

### What the caller does

After every call to a routine or to a libcluck function behind a CLU operation, the caller
switches on the status:

```llvm
%st = call i32 @signaller(ptr %buf, i64 %i)
switch i32 %st, label %bad_status [
  i32 0, label %call.ok
  i32 1, label %call.failure
  i32 2, label %call.negative
  i32 3, label %call.zero
]
```

The switch has one case for 0, one for 1, and one for each declared signal. Each signal case
branches to a landing block for that exception. `%call.ok` loads the results from the buffer and
continues with the rest of the expression or statement.

Because the `switch` after every call ends the current block, the rest of the expression
continues in `%call.ok`. Code that builds a `phi` after evaluating an operand, such as `cand` and
`cor`, must take the incoming block from the builder's current block after compiling the operand,
not from the block where the operand started. When `cand` or `cor` skips its right operand, none
of the calls in that operand run, so none of them can signal.

The default case calls `CLU_RT_bad_status`, which prints the status and aborts. A callee only
returns an undeclared status when the compiler or libcluck has a bug. That isn't an exception, and
CLU code can't catch it.

Today `return_type()` in `src/codegen/typespec.rs` chooses how results are returned. Under this
design every routine returns `i32`, and a new helper computes `N` for the buffer. The struct
return used for multiple return values goes away, along with the unused `i64` that routines
without results return.

Every routine then has the same LLVM shape, so the LLVM function type no longer says what a callee
returns or signals. `codegen_call` in `src/codegen/mod.rs` looks only at the LLVM function today.
Under this design a call site takes the result types and the sorted signal list from the callee's
semantic signature. `Prototype` and the procedure library carry only argument and result types
now, so the signals clause work adds the signal lists to them.

The runtime cost is one `switch` after each call. On the normal path that compiles to a compare
and a predicted branch, and a signal costs no more than a normal return.

## Compiling handlers

### The handler stack

Code generation keeps a stack of handler frames, just as it keeps a loop stack for `break` and
`continue`. Compiling an `except` statement pushes a frame while code generation compiles the
attached statement. Each frame lists the statement's `when` handlers and its `others` handler, if
it has one.

The bottom frame of every routine is the implicit handler from rule 6. It catches every name.

To resolve the handler for a name at a raise site, code generation walks the frames from innermost
to outermost:

1. If the frame has a `when` handler for the name, use it.
2. Otherwise, if the frame has an `others` handler, use it.
3. Otherwise, continue to the enclosing frame.

Because the bottom frame matches every name, the search always succeeds.

The bottom frame turns every name except `failure` into `failure("unhandled exception: <name>")`.
That includes any name the routine itself declares. Only a `signal` or a `resignal` passes a name
on to the caller.

A "raise site" is any point where an exception can be raised:

- a call to a routine;
- a call to a libcluck function;
- an inline operation that can signal, such as `int$add` signalling `overflow`;
- an `exit` statement.

### Compiling an `except` statement

Call the whole statement X and the statement the handlers are attached to S. Code generation:

1. Allocates the handlers' variables in the entry block, one `alloca` each.
2. Creates a block for each handler's body, and a block for the code after X.
3. Pushes X's frame, compiles S, and pops the frame. Code generation must pop the frame on every
   exit path, including errors, just like the scope and loop stacks. If S doesn't terminate, it
   branches to the block after X.
4. Compiles each handler's body in a new scope that holds its variables. If a body doesn't
   terminate, it branches to the block after X.
5. Continues in the block after X. If S and every handler body terminate, nothing branches to that
   block. Because it still needs a terminator, code generation emits `unreachable` there, as it
   does for `if`.

S isn't a scoping unit (§8.1), so compiling it doesn't push a scope. A declaration in S stays in
scope in the handlers and after X:

```clu
x: int := f()
    except when e: x := 0
    end
y: int := x + 1   % x is in scope here
```

If the handler didn't assign `x`, the read in `y`'s declaration would be the uninitialized-variable
case from §8.2.1.

Because code generation pops the frame before compiling the handler bodies, an exception raised
inside a handler body can't match X's handlers, which satisfies rule 4.

`break` and `continue` inside S or a handler body jump to the innermost enclosing loop, as they do
now. The handler stack exists only at compile time, so leaving X this way needs no cleanup at run
time.

### Landing blocks

Each raise site gets one landing block per exception name it can raise. The block moves any
exception values to where the handler expects them, then transfers control:

| The handler | The landing block |
|---|---|
| `when name (x: T, ...)` | Loads each value from the buffer, stores it in the handler's variable, and branches. |
| `when name (*)` | Branches and discards the values. |
| `when name`, for a signal without values | Branches. |
| `others (s: string)` | Stores the name as a constant string in `s`, and branches. |
| `others` | Branches. |
| The implicit handler, for `failure` | Copies slot 0 into slot 0 of `%out`, the buffer the routine's caller passed in, and returns 1. |
| The implicit handler, for any other name | Stores the constant string `"unhandled exception: <name>"` in slot 0 of `%out` and returns 1. |

The exception name is fixed at compile time for every landing block. Both the `others` variable
and the "unhandled exception" message use constant strings, so no string is built at run time.

Semantic analysis checks these rules before code generation runs:

- A `signal` names a declared signal or `failure`. It has exactly the declared number of values,
  or one for `failure`, and each value's type is included in the declared type, or is `string`
  for `failure` (§12.1).
- A `when` handler's variables must have the same count as the values of every exception it can
  catch, and exactly equal types (§12.2). Inclusion isn't enough here, so a `when e (x: any)`
  can't catch an `e(int)`. A `when` with no variables has a count of zero, so `when e:` can't
  catch an `e(int)` either. Only `when e (*):` ignores the values.
- Semantic analysis decides which exceptions can reach a handler from the source program, using
  each callee's static signature, not from the code that code generation emits. Every invocation
  can raise `failure(string)` (§12), including built-in operations that code generation emits
  inline, such as `int$add`. So `x: int := int$add(a, b) except when failure (n: int): ... end` is
  a type error, even though code generation emits no `failure` landing block for the inline add.
  An exception caught by a closer handler doesn't count, so an inner `when e (x: int)` and an
  outer `when e (s: string)` can both be legal. Semantic analysis still checks a handler that no
  exception can reach. Its variable declarations and body must be valid. A read of an
  uninitialized variable can also raise `failure` (§8.2.1). The work on uninitialized variables
  decides when semantic analysis counts that. Semantic analysis searches handlers in the same
  order as code generation.
- An `others` handler's variable must be a `string` (§12.2).
- A handler's variables can't reuse a name that is already in scope, because CLU forbids
  redefining a name in a nested scope (§8.1).
- The names in a signals clause must be distinct, and none can be `failure` (§13.1).
- The names across all `when` handlers of one `except` statement must be distinct (§12.2).
- The names in a `resignal` must be distinct, and each must be a declared signal or `failure`
  (§12.3).
- Every exception that a `resignal` catches must carry the same number of values that the
  routine declares for that name, with equal types, or one `string` for `failure` (§12.3).
  Without this check, a buffer sized for one value could be read as two.
- An `exit`'s values must have the same count as its target handler's variables, and equal types
  (§12.4).

Checking `when` and `resignal` needs the value types of every built-in operation's signals, such
as the `string` that `stream$putl`'s `not_possible` carries. `src/semantic/builtins.rs` lists only
the signal names today, so the `except` and `when` handler work adds their value types.

### Inline operations

The `int` operations in `src/codegen/int_ops.rs` currently call `llvm.trap` when they would
signal. Under this design they branch to the landing block for their exception instead. These
exceptions carry no values, so they don't use a buffer.

Infix and prefix `int` operators don't go through `int_ops.rs` yet. They compile straight to LLVM
instructions and check nothing. Today `+`, `-` and `*` wrap, and `/` and `//` by zero are
undefined behaviour in LLVM. Rewriting operators as type operations routes them through the
built-in operation table, after which they raise exceptions like the named operations.

### `exit`

`exit name(e1, ..., en)` evaluates all its expressions from left to right, then stores them
directly into the target handler's variables and branches to the handler's body. It doesn't use a
buffer or a status.

The manual says an `exit` can't go to the implicit handler of a `resignal` or to the implicit
`failure` handler (§12.4). It doesn't say whether an `exit` skips past those, or past an `others`
handler, to reach an explicit `when` further out. This design takes the strict reading. The
closest handler for the name must be an explicit `when`, or the `exit` is a compile error. A
strict rule can be loosened later without breaking existing programs. The `exit` work should
confirm this.

§12.4 also gives the handler form an `exit` needs as `when name, ... [(decl, ...)]`, which leaves
out `when name (*)`. The manual doesn't say whether that omission is deliberate. The strict
reading rejects an `exit` whose closest handler is a `(*)` handler. The `exit` work should settle
this question too.

An `exit failure(s)` can target an explicit `when failure (s: string)` handler in the same
routine, and it carries one `string`. §12.4 only forbids exits to the implicit `failure` handler.
The `exit` work decides whether an `exit failure` with a value that isn't a string is legal when
no other `failure` can reach that handler.

### `resignal` and own variables

`resignal` desugars into an `except` statement. Because semantic analysis runs before desugaring,
it can still reject an `exit` aimed at a `resignal`, and it checks the values a `resignal` catches
before the handlers exist. The handler variables that desugaring adds need names that no CLU
identifier can spell, such as names with an uppercase letter, because CLU forbids redefining a
name in a nested scope (§8.1).

Because the desugaring pass has no access to the routine's signature, semantic analysis stores the
resolved value types of each resignalled name, including `failure(string)`, on the `resignal` node
in the semantic tree.

An exception raised during an own variable's initialization goes directly to the routine's
implicit handler (§13.5). The manual doesn't say whether the next call retries that
initialization or finds the variable uninitialized. cluck treats initialization as part of the
routine's first call only, as §13.5 describes it. Each routine with initialized own variables has
one flag, which its first call sets before running any initializer. So:

- When an initializer fails, the own variables initialized before it keep their values, and the
  rest stay uninitialized.
- A call that reaches the routine again while its initialization is still running skips the
  initializers and sees the variables as they are. The `own_init` example in §13.5 needs this,
  since restarting the initialization would recurse forever.
- A later call doesn't retry an initialization that failed.

### `terminates()`

`signal` and `exit` statements terminate, like `return`. An `except` statement terminates only if
its statement and every one of its handler bodies terminate.

## Unhandled exceptions and the program's exit

The implicit handler in the bottom frame implements rule 6. An unhandled `failure` passes through
unchanged, and any other unhandled name becomes `failure("unhandled exception: <name>")`.

`start_up` has no CLU caller, so the generated `main` acts as its caller:

```llvm
define i32 @main() {
entry:
  %out = alloca [1 x i64], align 8
  call void @CLU_RT_init()
  %st = call i32 @start_up(ptr %out)
  switch i32 %st, label %bad_status [
    i32 0, label %normal
    i32 1, label %failure
  ]

normal:
  %result = load i64, ptr %out
  %code = trunc i64 %result to i32
  %exit = call i32 @CLU_RT_finish(i32 %code)
  ret i32 %exit

failure:
  %message = load ptr, ptr %out
  %failed = call i32 @CLU_RT_uncaught_failure(ptr %message)
  ret i32 %failed

bad_status:
  call void @CLU_RT_bad_status(i32 %st)
  unreachable
}
```

`main` sizes its buffer by the same rule as any other routine. In the example above, `start_up`
has no signals, so one slot is enough. A `start_up` with `signals (problem(int, int))` gets two.

When `start_up` has no results, `main` passes 0 to `CLU_RT_finish`. If `start_up` declares its own
signals, `main` handles them the same way an implicit handler does. Each declared signal gets a
case that passes the constant `"unhandled exception: <name>"` to `CLU_RT_uncaught_failure`.

`main` ends by returning the exit status rather than calling `exit()`. The tests in
`src/codegen/main_shim_tests.rs` run `main` in a JIT inside the test process, which a real
`exit()` would kill. Returning from `main` exits the process the same way.

- `CLU_RT_finish(status)` flushes stdout. If the flush fails, it prints a message on stderr and
  returns 1. Otherwise it returns `status`. This prevents a program that loses output on a failed
  stdout from exiting with success.
- `CLU_RT_uncaught_failure(message)` flushes stdout, prints `failure: <message>` and a newline on
  stderr, and returns 1. It writes exactly as many bytes as the message's stored size. Because a
  CLU string has no terminator and can contain a NUL byte, it can't go through `%s`.
- `CLU_RT_bad_status(status)` prints `cluck: internal error: invalid status <n>` on stderr and
  calls `abort()`. It never returns.

## libcluck

### Signalling from a runtime function

A libcluck function behind a CLU operation uses the same convention as compiled CLU. Its first
argument is the outcome buffer, and it returns a status:

```cpp
/* array$fetch: proctype (array[t], int) returns (t) signals (bounds)
   bounds is status 2. */
extern "C" uint32_t CLU_RT_array_fetch(clu_slot *out, void *array, int64_t index)
{
    auto *a = static_cast<cluck::RuntimeArray *>(array);
    if (index < a->low) {
        return CLU_RT_ARRAY_FETCH_BOUNDS;
    }
    const uint64_t offset = static_cast<uint64_t>(index) - static_cast<uint64_t>(a->low);
    if (offset >= static_cast<uint64_t>(a->size)) {
        return CLU_RT_ARRAY_FETCH_BOUNDS;
    }
    const size_t width = static_cast<size_t>(a->elem_size);
    std::memcpy(&out[0], static_cast<const uint8_t *>(a->elements) + offset * width, width);
    return CLU_RT_NORMAL;
}
```

The element size comes from the array header, never from an argument. `CLU_RT_array_create`
already rejects any size other than 1 or 8, so the copy never runs past slot 0. Because
`index - low` can overflow `int64_t`, the bounds check avoids signed subtraction; once `index` is
at least `low`, the unsigned difference is exact. The copy writes the element's bytes to the start
of slot 0, where the caller loads them.

A header in libcluck defines constants for the status numbers. `CLU_RT_NORMAL` is 0,
`CLU_RT_FAILURE` is 1, and each operation defines constants for its own signals, such as
`CLU_RT_INT_PARSE_BAD_FORMAT` (2) and `CLU_RT_INT_PARSE_OVERFLOW` (3). The compiler derives the
same numbers by sorting the `signals` list in `src/semantic/builtins.rs`. A test in `builtins.rs`
pins the status number of every signal for every runtime operation, so a mismatch fails the test
suite. That gives the same check that function signatures have today.

The `signals` list in `builtins.rs` follows the manual's order, which isn't always alphabetical:
`int$div` lists `zero_divide` before `overflow`. Appendix II says the order in which an operation
lists its signals is the order in which it checks the conditions. When more than one condition
holds, the first listed wins, whatever the status numbers say. For example,
`string$substr("abc", 0, -1)` signals `bounds`, not `negative_size`. That's why `builtins.rs`
keeps the manual's order and sorts only to number the statuses.

Every libcluck function behind a CLU operation uses this convention, even one that only signals
`failure`. Out of memory is a `failure`, so almost every function can signal.

### Failure messages

`failure`'s message is a CLU string. `CLU_RT_init` builds the out-of-memory message once, before
any CLU code runs, and keeps it in a global:

```cpp
static cluck::RuntimeString *out_of_memory;

/* In CLU_RT_init: */
out_of_memory = cluck::new_string(reinterpret_cast<const uint8_t *>("out of memory"), 13);

/* Wherever an allocation fails: */
return cluck::fail(out, out_of_memory);
```

The collector scans static storage, so the global keeps the string alive. `primary_output` in
`stream.cpp` stays alive the same way. If this first allocation fails, `CLU_RT_init` aborts, because
no CLU code is running yet that could handle it.

`cluck::fail` stores the message in slot 0 and returns `CLU_RT_FAILURE`. A message with runtime
details comes from `cluck::new_string`, which allocates with `GC_MALLOC_ATOMIC`.

Every allocation failure in libcluck becomes `failure("out of memory")`. That covers strings,
streams, creating an array, and growing an array. A grow that fails leaves the array unchanged.
Today `cluck::new_string` and `cluck::new_stream` abort when an allocation fails. The calling
convention change updates them to return `nullptr`, and every caller returns
`failure("out of memory")` instead. Two other allocation sites also abort today: the scratch
buffer `CLU_RT_real_parse` allocates in `real.cpp`, and the element storage `CLU_RT_string_s2ac`
allocates in `clu_string.cpp`. `CLU_RT_string_s2ac` also calls `CLU_RT_array_create`, so it has to
pass on that call's failure before it touches the array. `real$parse` also creates a C locale with
`newlocale`. The calling convention change decides whether a `newlocale` failure counts as out of
memory. A caller that adds a length to a size it was given checks for overflow first.

libcluck also signals some of the manual's failures the same way, such as an array whose high
bound would overflow (Appendix II, section 7).

### Out of memory and runtime bugs

When the garbage collector can't allocate, the runtime function returns `failure("out of memory")`
with the string built at start-up. Because nothing is allocated, this works even when the heap is
full.
CLU code can catch it like any other `failure`. If nothing does, `main` prints it.

A broken invariant inside libcluck, or an undeclared status returned by a callee, is a bug. The
runtime prints a message on stderr and calls `abort()`, which CLU code can't catch.

## Native modules

`include/clu/abi.h` defines the native module ABI. Nothing implements it yet. This section
specifies how ABI signals map onto the calling convention, so adding the bridge won't require
changes to compiled code.

Compiled code calls a native procedure the same way it calls a CLU routine, with a status and an
outcome buffer. A bridge runs between the caller and the native function. It wraps the arguments
as `clu_value` handles, fills in the `clu_call_v1` frame, calls the native function, and converts
what comes back into a status and slots. The ABI itself doesn't change.

The ABI's signal objects, created by `make_signal_utf8` and carried in `clu_call_v1.signal`, stay
inside the bridge. Compiled CLU never receives one.

When a native procedure returns to the bridge:

| The native procedure returns | The CLU caller gets |
|---|---|
| `CLU_STATUS_OK` | Status 0, with the results converted into slots. |
| `CLU_STATUS_SIGNAL` with `failure` and one string | Status 1 and the string. |
| `CLU_STATUS_SIGNAL` with a declared name and the declared values | That name's status number, with the values converted into slots. |
| `CLU_STATUS_SIGNAL` with a name the interface doesn't declare | Status 1 and `"unhandled exception: <name>"`, with the name in lowercase, just as the implicit handler does. Because the name is only known at run time, the bridge builds this message with `cluck::new_string`. If building the message fails, or the prefix plus the name is too long for a string, the bridge stores the prebuilt out-of-memory message instead. It never stores a null pointer as a `failure` message. |
| `CLU_STATUS_SIGNAL` with a declared name but the wrong values | An ABI violation. Abort. |
| `CLU_STATUS_PANIC` | Print the pending panic message, or a default message naming the procedure if none was recorded, and abort. Under the ABI, panics can't be caught. |
| Any other status | An ABI violation. Abort. |

The compiler can't check native code, so the bridge validates everything a native call returns
before passing it to compiled code:

- On `CLU_STATUS_OK` or `CLU_STATUS_SIGNAL`, no panic may be pending in the context. A native
  function can ignore a failed host call, such as an allocation or a string that isn't valid UTF-8,
  and still return one of those statuses. A pending panic means the call failed, so the bridge
  aborts before it looks at the results or the signal.
- On `CLU_STATUS_OK`, `result_count` equals the interface's count, `signal` is still
  `CLU_VALUE_INVALID`, and each result's type is *included in* its declared type (§9.1), as for
  compiled code.
- On `CLU_STATUS_SIGNAL`, `result_count` is zero, `signal` is a signal value, and its name is
  valid UTF-8. A `failure` carries exactly one string. A declared name carries the declared number
  of values, and each value's type is *included in* its declared type (§9.1).
- On `CLU_STATUS_PANIC`, `result_count` is zero, and a panic message is normally pending. The
  bridge prints the panic message and aborts.
- A value's kind alone doesn't establish its type. Arrays, streams and records all share
  `CLU_VALUE_KIND_OTHER`, so the bridge checks a value's type with `type_of`. A native procedure
  declared `returns (any)` returns a value of some concrete type, such as an `int`. The bridge
  checks that type against the declared type, then converts the value to the declared type before
  it writes the slot. The `any` type work defines that conversion.
- A `char` must be at most 255, because a cluck `char` is one byte and the ABI allows any Unicode
  scalar value. A `real` must be zero of either sign or a normal finite value. libcluck's `Real`
  excludes infinities, NaNs and subnormals, within the freedom Appendix II, section 4 gives an
  implementation. `real.cpp` sets `Real_Min` to `DBL_MIN`. These domain checks apply to every
  value the bridge writes into a slot, including values headed for an `any`.
- CLU doesn't distinguish upper and lower case in names (§6.2). The bridge lowercases the ASCII
  letters in a native signal name before comparing it with `failure` and the declared names, so
  `"Overflow"` reaches a `when overflow:` handler. After lowercasing, the bridge compares names
  byte for byte, so an undeclared name can't match a declared one.

If any check fails, the bridge treats it as an ABI violation and aborts.

Under the ABI, a host function that can't allocate records a panic. Running out of memory inside
native code aborts the program, so CLU code can't catch it there the way it can everywhere else.
The bridge's own allocations, such as wrapping arguments as handles, still return
`failure("out of memory")`.

Handles returned by a native call stay valid until the bridge releases the call's roots. The bridge
converts every result and every signal value into its slot before releasing those roots. Once
converted, each value is in the caller's stack buffer, which the collector scans. Because
`signal_name_utf8` returns a borrowed pointer that becomes invalid on the next host call, the
bridge compares the name before calling another host function. It copies the lowercased name into a
new string only when it needs the name for a message.

Values going from CLU to native code, and values coming back into CLU through `host->call`, need
the same domain checks. A cluck `char` is one byte, while the ABI's characters go up to 0x10FFFF.
A cluck string is any sequence of bytes, while ABI strings must be valid UTF-8. The native bridge
design decides how strings and characters convert in each direction, and what happens when a value
can't convert.

When native code calls a CLU procedure value through `host->call`:

| The CLU procedure returns | `host->call` gives |
|---|---|
| Status 0 | `CLU_STATUS_OK`, with the results converted to `clu_value`s. |
| Status 1 | `CLU_STATUS_SIGNAL`, with a `failure` signal carrying the message. |
| From 2 up to the last declared signal | `CLU_STATUS_SIGNAL`, with a signal named after the status. |
| Any other status | Calls `CLU_RT_bad_status`, which aborts, as at every other call site. `CLU_STATUS_PANIC` is for the boundary errors that ABI v1 defines. |

The bridge range-checks the status, then decodes it with the procedure type's sorted signal list,
which is another reason the numbering has to come from the type alone.

The bridge needs that list at run time, along with the procedure's argument and result types to
convert values and size the buffer. Any procedure value passed to native code carries a type
descriptor with its argument types, its result types, and its sorted signal names and value types.
The native bridge design covers the descriptor and the rest of the bridge.

## Worked example

This is the manual's `signaller` from §12.1, with a caller:

```clu
signaller = proc (i: int) returns (int) signals (zero, negative(int))
    if i < 0 then
        signal negative(-i)
    elseif i > 0 then
        return (i)
    else
        signal zero
    end
end signaller

classify = proc (i: int) returns (int)
    n: int
    n := signaller(i)
        except
            when negative (m: int):
                n := m
            when zero:
                n := 0
        end
    return (n)
end classify
```

`signaller`'s statuses are 0 for normal return, 1 for `failure`, 2 for `negative`, and 3 for
`zero`. `-i` is `int$minus`, which signals `overflow` when `i` is the most negative `int`.
`signaller` has no handler for it.

In the IR below, `alloca` reserves stack space, `switch` is a multi-way branch, and `ret` returns
from the function. The example tidies up names for readability and omits declarations.

```llvm
@unhandled.overflow = private unnamed_addr constant { i64, [29 x i8] }
    { i64 29, [29 x i8] c"unhandled exception: overflow" }

define i32 @signaller(ptr %out, i64 %i) {
entry:
  %is_negative = icmp slt i64 %i, 0
  br i1 %is_negative, label %negative, label %not_negative

negative:                          ; signal negative(-i)
  %minus = call { i64, i1 } @llvm.ssub.with.overflow.i64(i64 0, i64 %i)
  %overflowed = extractvalue { i64, i1 } %minus, 1
  br i1 %overflowed, label %minus.overflow, label %minus.ok

minus.ok:
  %value = extractvalue { i64, i1 } %minus, 0
  store i64 %value, ptr %out       ; slot 0 holds negative's value
  ret i32 2                        ; negative

not_negative:
  %is_positive = icmp sgt i64 %i, 0
  br i1 %is_positive, label %positive, label %zero

positive:                          ; return (i)
  store i64 %i, ptr %out
  ret i32 0                        ; normal

zero:                              ; signal zero
  ret i32 3                        ; zero

minus.overflow:                    ; landing block: the implicit handler
  store ptr @unhandled.overflow, ptr %out
  ret i32 1                        ; failure
}

define i32 @classify(ptr %out, i64 %i) {
entry:
  %n = alloca i64, align 8
  %m = alloca i64, align 8
  %buf = alloca [1 x i64], align 8
  %st = call i32 @signaller(ptr %buf, i64 %i)
  switch i32 %st, label %bad_status [
    i32 0, label %call.ok
    i32 1, label %call.failure
    i32 2, label %call.negative
    i32 3, label %call.zero
  ]

call.ok:                           ; n := signaller(i)
  %result = load i64, ptr %buf
  store i64 %result, ptr %n
  br label %after_except

call.negative:                     ; landing block: the value goes into m
  %signal_value = load i64, ptr %buf
  store i64 %signal_value, ptr %m
  br label %when.negative

call.zero:                         ; landing block: nothing to copy
  br label %when.zero

call.failure:                      ; landing block: the implicit handler passes failure on
  %message = load ptr, ptr %buf
  store ptr %message, ptr %out
  ret i32 1

when.negative:                     ; n := m
  %m.value = load i64, ptr %m
  store i64 %m.value, ptr %n
  br label %after_except

when.zero:                         ; n := 0
  store i64 0, ptr %n
  br label %after_except

after_except:                      ; return (n)
  %n.value = load i64, ptr %n
  store i64 %n.value, ptr %out
  ret i32 0

bad_status:
  call void @CLU_RT_bad_status(i32 %st)
  unreachable
}
```

`%buf` has one slot. `signaller` returns one `int`, `negative` carries one `int`, and `failure`
carries one string.

The table below traces `classify` for different arguments:

| Call | `signaller` | `classify` | Result |
|---|---|---|---|
| `classify(7)` | Puts 7 in slot 0 and returns 0. | `call.ok` sets `n` to 7. | Returns 7. |
| `classify(-5)` | Puts 5 in slot 0 and returns 2. | `call.negative` copies 5 into `m`, and the handler sets `n` to 5. | Returns 5. |
| `classify(0)` | Returns 3. | The `zero` handler sets `n` to 0. | Returns 0. |
| `classify` of the most negative `int` | `-i` overflows. The implicit handler puts `"unhandled exception: overflow"` in slot 0 and returns 1. | `call.failure` copies the message into its own slot 0 and returns 1. | `classify`'s caller gets the `failure`. |

If that last `failure` reaches `start_up` and nothing catches it, the program prints
`failure: unhandled exception: overflow` on stderr and exits with status 1.

## Left to other work

- **Iterators.** An iterator can signal, and a `for` statement can have handlers attached. The
  iterator design should reuse these status numbers and the outcome buffer for an iterator's
  exceptions. Those numbers can't also say whether the iterator yielded or finished, because an
  iterator can yield no values at all (§13.2). With status 0 and an empty buffer, "yielded
  nothing" and "done" would look the same, so the iterator design needs a separate way to tell
  them apart. Any transfer of control that leaves a `for` loop body closes every iterator it
  crosses, innermost first. That includes `break`, `return`, `signal`, an `exit` to a handler
  outside the loop, and an exception caught outside the loop. A handler inside the same loop, a
  `continue`, or a `break` out of a `while` nested in the loop body leaves the iterator running.
  A `return` or `signal` evaluates its values before the iterators close, because evaluating them
  can raise an exception that a handler inside the loop catches. Closing iterators matters for a
  native iterator, whose `close` the ABI says must run exactly once.
- **Type parameters.** In the manual, a `where` clause specifies the full type of each required
  operation (§13.4), so a matching operation has the same signals and status numbers. If the type
  parameter design ever lets an operation declare fewer signals than its `where` clause, it will
  have to remap the status numbers.
- **Procedure values.** Calls through procedure values use this same convention, with status
  numbers taken from the `proctype`. A procedure value passed to native code also needs its type
  descriptor at run time, as the native modules section describes, so the procedure values work
  should account for that descriptor. Every CLU value has to fit in one slot, so a procedure
  value is a single pointer.
- **The native bridge.** The native bridge design decides what builds the bridge, how the
  compiler gets a native procedure's types, and how modules are linked.
- **Uninitialized variables.** Under §8.2.1, reading an uninitialized variable signals
  `failure("uninitialized variable")` at run time if the compiler doesn't reject it. Unless the
  work on uninitialized variables rejects every uninitialized read at compile time, it needs a
  runtime check that signals `failure` through this convention.
- **Constant expressions.** Under §8.3.2, a program is illegal if evaluating a constant expression
  would signal, such as an equate `bad = 1 / 0`, even if nothing uses it. Constant evaluation
  rejects it at compile time. The equates work handles this.
- **`cvt` in a cluster operation's signals clause.** Inside a cluster operation, `cvt` means the
  representation type, and outside it means the abstract type (§13.3). Because `resignal` needs
  equal types, semantic analysis rejects `helper(up(x)) resignal bad` when `helper` signals
  `bad(box)` and the operation declares `bad(cvt)`. The operation has to catch `bad`, convert the
  value with `down`, and signal it instead. Don't add an implicit conversion. This belongs to the
  cluster work.
- **`force[T]`.** It has type `proctype (any) returns (T) signals (wrong_type)` (§10.11), so
  `wrong_type` is status 2 with no values. Code can call it directly or use it as a procedure
  value. It belongs with the `any` type and procedure values work.

## Rejected alternatives

**Status in a struct return.** This would keep the struct return used for multiple return values,
add the status as its first field, and pass signal values through a separate pointer so results
stay in registers. However, how C returns a struct depends on the target and the struct's fields,
and an LLVM struct return of the same layout doesn't always match C. Code generation would have to
replicate each target's C rules to call libcluck safely, or maintain a second calling convention.

**LLVM unwinding, as C++ does it.** Calls would use `invoke` with a `landingpad` to catch signals.
A normal return has no extra cost, but a signal costs thousands of times more than a return
because the unwinder has to read tables to find the handler. CLU uses signals for ordinary control
flow, like `end_of_file` in the manual's §12.5 example, and a signal only travels one call up,
which is the worst case for unwinding. libcluck would also need the C++ unwinder, which it avoids
today.

**setjmp and longjmp.** Entering every handler would pay for a `setjmp`, whether or not anything
signals. LLVM also marks functions that call `setjmp` as `returns_twice`, which disables several
optimizations across the whole function.

**One global slot for the pending signal.** A routine would return its results as usual and leave
signal details in a global. Every call would still need a check afterwards. Any later call can
overwrite the global, so the caller would have to copy the values out immediately, which is
already what the stack buffer does. The native ABI also avoids "global arrays of signal arguments"
on purpose.

**Numbering in header order, or comparing names by address.** Header order breaks procedure values
whose type lists the signals in another order. Comparing addresses of shared name constants relies
on the linker merging duplicate constants, which Linux, macOS, and Windows handle differently.
