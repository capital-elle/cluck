# How iterators are compiled

This is the design for CLU iterators and `for` statements in cluck. It covers how a `for` statement
runs an iterator, how control leaves a loop body, how iterators nest, and how libcluck provides the
built-in iterators. It uses the status numbers and outcome buffer from `exceptions.md`.

Section numbers refer to the CLU reference manual in `clu_docs/`.

## What the manual requires

1. Only a `for` statement can invoke an iterator (§11.5.2, §13.2).
2. An iterator produces a sequence of items. Each item is zero or more objects (§11.5.2).
3. A `for` statement starts by invoking the iterator, which either yields an item or terminates.
   When the iterator yields, it pauses. The `for` statement assigns the item to the loop variables
   and runs the loop body. Once the loop body finishes, the iterator resumes where it paused. When
   the iterator terminates, the `for` statement terminates (§11.5.2).
4. `yield` can appear only in an iterator. It evaluates its expressions from left to right and
   passes the values to the `for` statement (§11.8).
5. An iterator terminates the way a procedure does, except it returns no results (§11.7, §13.2).
   Like a procedure, it can signal (§1.2).
6. `break` in the loop body ends both the `for` statement and the iterator (§11.5.4). `return`,
   `signal`, `exit`, and exceptions can also leave the loop body (§11.7, §12).
7. The `decl` form of `for` declares new loop variables local to the `for` statement. The `idn` form
   assigns to variables that are already declared (§11.5.2).

Under rule 1, an iterator cannot outlive the `for` statement that started it, so it needs no
separate stack and no heap-allocated state. Code generation turns the loop body into a separate
function, the **body function**, and passes it to the iterator. Yielding an item calls the body
function. Returning from the body function resumes the iterator on the same stack.

Liskov's "A History of CLU" (§3.10) describes the original implementation in the same terms. She
writes that "a yield effectively calls the loop body, which returns to the iterator when it is
finished," and that "Imposing the limitations on iterators was done to get the efficient, single
stack implementation." cluck follows that design.

## Decisions

| Question                                                | Decision                                                                                                        |
| ------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| How a `for` statement runs its loop body                | Code generation moves the loop body into a separate body function. The iterator calls it once per item.         |
| How yielded values reach the loop body                  | The iterator writes them into 8-byte slots, the same layout `exceptions.md` uses for results and signal values. |
| How the loop body stops the iterator                    | The body function returns 1 for stop instead of 0 for next.                                                     |
| How the `for` statement selects the target after a stop | Before returning 1, the body function stores a stop code in the `for` statement's stack variable.               |
| What stopping an iterator does                          | The iterator returns status 0. No other code in the iterator runs.                                              |
| How an iterator reports an exception                    | It returns a status number, as a procedure does.                                                                |
| How libcluck provides built-in iterators                | Each built-in iterator is a libcluck function with the same calling convention.                                 |

Because a yield calls the body function and finishing returns from the iterator, the caller always
distinguishes an item with zero values from the end of the iterator.

## The calling convention

A `for` statement and an iterator use two functions: the iterator itself and the body function
generated for the `for` statement.

### An iterator

Direct calls to ordinary compiled and libcluck iterators use this signature:

```llvm
define i32 @name(ptr %out, ptr %body, ptr %env, <the iterator's arguments>)
```

Here `i32` is a 32-bit integer and `ptr` is a pointer.

[Parameterized iterators and calls through iterator values](type-parameters.md#calling-conventions-and-routine-values)
insert `ptr %inst` after `%env` and pass one `i64` per source argument. The iterator gets its
own instance. If the enclosing routine is generic, the compiler captures that routine's instance
in `%env` for the loop body. Nesting loops never changes which instance a body sees.

- `%out` is the outcome buffer from `exceptions.md`, which the iterator writes to if it signals.
- `%body` is a pointer to the body function for the `for` statement.
- `%env` is a pointer to the environment, described below. The iterator passes `%env` back to
  `%body` on every yield and never inspects what it points to.

The returned `i32` uses the same status numbering as a procedure:

- Status 0 means the iterator finished normally. Because an iterator returns no results, it writes
  nothing to `%out` on status 0. Both `return` and reaching the end of an iterator's body return
  status 0. The procedure rule that signals `failure("no return values")` does not apply.
- Status 1 means `failure`. The iterator stores the message string in slot 0 of `%out`.
- Declared signals start at status 2, ordered by signal name.

### Declaring iterators

Before emitting any routine bodies, declare all local procedures and iterators, including cluster
operations. A `for` statement can then call an iterator defined later in the file. For calls into
another module, extend the semantic `Prototype` to carry `Outputs` in place of its procedure-only
`returns` list. Collect external iterator prototypes for both top-level and cluster calls.

Use the semantic signature for both paths. Its `Outputs` distinguishes `Returns([])` from
`Yields([])` even when neither passes any values. Keep the caller-visible argument and yield types
in declaration order, including the abstract type for a `cvt` position. Sort exceptions by name,
preserving the order of each exception's payload. Check this information when reusing a declaration.
For example, two iterators with the same arguments that yield an `int` and a `string` respectively
have identical LLVM function types, but their body functions would read the same slot differently.

Ordinary entries use `CLU_v1_iter_` and `CLU_v1_proc_` and generic entries use `CLU_v1_generic_`.
Both include a [fingerprint of the public interface](type-parameters.md#symbols-interning-and-own-storage).
The iterator call passes `%body` and `%env` before any instance or source arguments to
`call_routine`, which supplies `%out` and dispatches the status. Only its normal return reaches
the stop-code switch.

### The body function

Code generation compiles each `for` statement's body into its own LLVM function:

```llvm
define private i32 @routine.for.0(ptr %env, ptr %values)
```

`private` marks the function as internal to the compiled module. Its name begins with the enclosing
routine's symbol followed by a dot. Because CLU identifiers never contain dots, this name cannot
collide with a CLU routine.

`%values` points to the item's values, laid out in 8-byte slots like an outcome buffer. When an item
has no values, the body function reads no slots, so `%values` may be any pointer, including null.

The body function returns `0`, called **next**, when the iterator should continue to the next item.
It returns `1`, called **stop**, when the iterator must end.

### `yield`

`yield (e1, ..., en)` evaluates all its expressions from left to right, writes the results into
slots 0 through `n - 1` of the current function's outcome buffer, and calls `%body`:

```llvm
store i64 %value, ptr %buf
%next = call i32 %body(ptr %env, ptr %buf)
%stop = icmp ne i32 %next, 0
br i1 %stop, label %yield.stop, label %yield.next
```

Here `icmp ne` checks whether `%next` is nonzero, and `br` branches to `%yield.stop` if the body
function returned stop or `%yield.next` otherwise.

Four rules apply to `yield`:

- **Buffer sharing and sizing.** Because the body function reads the item from `%values` before
  making any calls, reusing the current function's outcome buffer is safe for the same reason calls
  share it in `exceptions.md`. Take the maximum of the item size and the space required by any call
  in the yield expressions or conversions. All expressions and conversions finish before the
  first item slot is written. For an empty item pass null if the function has no buffer.
- **Type conversions.** Each yielded value must have a type included in the declared yield type
  (§11.8). Like `return`, `yield` converts each value to the declared type before storing it in a
  slot. In a cluster operation declaring `yields (cvt)`, the expression has the representation type
  and `yield` converts it to the cluster's word, as `returns (cvt)` does (§13.3).
- **Exceptions in yield expressions.** Because the iterator evaluates every yield expression before
  calling `%body`, any exception from those expressions is raised in the iterator before the loop
  body runs. The iterator's own handlers or its implicit handler catch it.
- **Stopping on yield.** When `%body` returns 1, `%yield.stop` returns status 0 from the iterator,
  like a `return` with no values. Nothing else in the iterator runs, including its handlers. A
  failure in the body function follows the caller's handlers. The iterator sees only stop.

### Rules for iterators

Code generation enforces these rules for compiled iterators. libcluck iterators and native iterators
must follow them too:

- Call the body function only while the iterator is running, never after it returns.
- Once the body function returns 1 for stop, do not call it again. Return status 0 without writing
  to `%out`. A compiled iterator returns right away. A native iterator may release resources it
  holds before returning.
- Pass a pointer to one slot for each value in the item.

`native-abi.md` specifies the full rules for native iterators.

## Compiling a `for` statement

To compile `for x: int in it(a, b) do body end`, code generation performs seven steps:

1. Open a new variable scope for the `for` statement. In the `decl` form, reserve stack space for
   the loop variables in that scope with `alloca` in the current function's entry block.
2. Evaluate the iterator primary once, including any instance lookup. Evaluate `a` and `b` from
   left to right, then convert them to the declared argument types (§9.3).
3. Plan the environment layout and compile `body` into a new body function.
4. Fill the environment array using that same layout.
5. Store `0` into the `for` statement's stop code variable.
6. Pass the outcome buffer, body function, environment, any required instance and the arguments.
   Branch on the returned status with `switch`, a multi-way branch, as
   after any procedure call. Any exception the iterator signals goes to the handlers around the
   `for` statement, never to handlers inside the loop body.
7. In the status-0 case, use `switch` on the stop code to transfer control to the target, then close
   the scope.

Neither a `for` statement nor a `yield` statement terminates in the sense of `terminates()`. Even if
every path through a loop body leaves the `for` statement, the iterator may yield zero items and
fall through.

### The environment

Because the body function is a separate LLVM function, it cannot refer to the `alloca`s of the
enclosing function. Instead, the enclosing function stores the needed addresses in an
**environment**, a pointer array `[k x ptr]` allocated in the enclosing function's entry block.

| Entry    | Holds                                                                                                                                               |
| -------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0        | The address of the `for` statement's stop code variable.                                                                                            |
| 1        | The enclosing routine's `%out` buffer, where `return` and `signal` write values.                                                                    |
| 2, 3     | In an iterator only, the iterator's own `%body` and `%env`, so a `yield` inside the loop body can call the iterator's caller.                       |
| Next     | In a generic routine, the enclosing routine's `%inst`.                                                                                            |
| The rest | Addresses of locals, loop variables and enclosing handler variables. Each variable's initialized bit, when needed, follows its address by reference. |

The body reaches a generic routine's `own` variables through the captured instance and the
cluster's through its enclosing instance. This includes their initialized bits. A nested loop
forwards the same instance, even if the inner iterator has a different one. Variables owned by
an unparameterized module still live in globals.

Build the layout once. After the fixed entries, list locals from outermost scope to innermost,
sorting names within each scope because the scope maps have no stable iteration order. Then list
enclosing handler frames from outermost to innermost, with handlers and their variables in source
order. Identify a handler variable by its binding, since two handlers can use the same name. Use
this layout both to fill the array and to reload the addresses. Capturing every local avoids a
separate pass to find which ones the body uses.

Only the routine's own body functions read its environment, so the layout is private to code
generation. The iterator treats `%env` as an opaque pointer and passes it unchanged to the body
function.

The `decl` form creates new storage. The `idn` form writes through the existing bindings, which may
already be captured by an outer loop or refer to own variables. If the iterator yields no items,
those bindings keep their previous values.

### Inside the body function

The body function's entry block loads the environment and the yielded item:

1. Load every address from `%env`.
2. Add each local variable to the body function's scope under its original name. If the `for` is
   inside a handler's body, that handler's parameters are ordinary locals. Variables belonging to
   handlers that could catch an exception from the loop are out of scope. Put their addresses only
   into the handler frames rebuilt for the body function.
3. Load the whole item from `%values` using the iterator's declared yield widths. Convert each
   value to the corresponding loop variable's type (§11.5.2). For example, an `int` yielded to
   an `any` variable needs a box. Only after all conversions succeed does the body store the
   values and set their initialized bits. If boxing fails, the old bindings survive. The body
   saves the transfer to the handler around the loop and returns stop before running any user
   statements. An exception evaluating a `yield` inside the iterator follows the iterator's
   handlers instead.

Code generation counts calls, including implicit lookups and boxing, and `yield` statements in
each function. The enclosing function counts the iterator primary, the argument expressions
and the iterator call. The loop body has a separate buffer. The iterator call needs room
for `failure` and for any values carried by the iterator's declared signals.

### Emitting a function inside another function

A loop body is a separate LLVM function within the same CLU routine. A record helper is a separate
function with its own return path. Both can be generated while compiling another loop body.

Factor the save and restore logic in `emit_helper` into one operation in `CodeGenContext`. Keep the
module, declarations and helper cache shared. Give each LLVM function its own insertion position,
scope, loop and handler stacks, scratch buffer and return destination. Restore the previous state on
success and on every error path. Verify the new function before emitting a reference to it, so a
failed function can be deleted safely.

A body function inherits the CLU routine's signal list. Load the routine's `%out` from entry 1 of
`%env` and, in an iterator, its callback and environment from entries 2 and 3. Rebuild the enclosing
handler bindings with addresses valid in this function. A helper starts with no enclosing handlers
or loop targets and returns its own status directly. This matters when the first use of a record
operation occurs inside a loop body.

### Leaving the loop body

Statements inside a body function compile normally unless control transfers outside the body
function. LLVM cannot branch from one function into another. A `continue` asks for the next item. A
`break` stops the iterator with the stop code still at zero. For any other transfer out of the body
function, it stores a nonzero stop code and returns `1`.

Because CLU's control flow is static, code generation knows every target at compile time. The body
function stores values before returning `1`, as in straight-line code. A landing block stores
exception values into the target handler's variables through the environment. A `return` or `signal`
stores its values into the routine's `%out`.

| Action in the loop body                                                             | What happens                                                                                                                                                                                  |
| ----------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reaching the end of the loop body, or `continue` for this `for` statement           | The body function returns 0 for next. The iterator continues.                                                                                                                                 |
| `break` for this `for` statement                                                    | The body function returns 1 for stop and leaves the stop code at 0. Control continues after the `for` statement.                                                                              |
| `break` or `continue` for a loop inside the loop body                               | The body function branches inside itself. The iterator keeps running.                                                                                                                         |
| Exception or `exit` caught inside the loop body                                     | The landing block branches inside the body function. The iterator keeps running.                                                                                                              |
| Exception or `exit` caught outside the `for` statement                              | The landing block stores any values in the handler's variables, stores the handler's stop code, and returns 1 for stop. Control transfers to the handler once the iterator returns.           |
| `return (e1, ..., en)`                                                              | The body function evaluates the expressions, stores the results in the routine's `%out`, stores the normal-return stop code, and returns 1 for stop. The routine then returns status 0.       |
| `signal name(...)`                                                                  | The body function evaluates the expressions, stores the values in the routine's `%out`, stores the signal's stop code, and returns 1 for stop. The routine then returns that signal's status. |
| Exception caught by the implicit handler                                            | The landing block stores the `failure` message in the routine's `%out`, stores the failure-return stop code, and returns 1 for stop. The routine then returns status 1.                       |
| A `yield` whose body function returns stop, inside a `for` statement in an iterator | The body function stores the stop code for returning status 0 and returns 1 for stop. The iterator then returns status 0.                                                                     |

`return` and `signal` evaluate all their expressions before storing a stop code or returning 1. A
handler inside the loop body can still catch an exception raised while evaluating those expressions.

Code generation creates a local block the first time the body needs each outside target.

- The block for this `for` statement's `continue` returns `0`.
- The block for this `for` statement's `break` returns `1`.
- The block for any other outside target stores that target's stop code and returns `1`.

Loop and handler lookup supply blocks in the current function, so `branch_to_loop`, `exit` and
exception landing blocks can still branch directly. Keep the choice of return destination in
`caller_buffer` and `return_status` in `src/codegen/outcome.rs`. Inside a body function they use the
captured `%out` and stop with the code for returning status `s`. This also handles implicit failure.
Even a loop containing only `total := total + x` may have to leave the routine if the addition
overflows and there is no enclosing handler.

### Stop codes

A **stop code** identifies where control goes after the iterator returns status 0:

- `0` means continue after the `for` statement, either because the iterator finished or because the
  loop body ran `break`.
- Each `for` statement numbers its own destinations from `1` in order of first use. A destination is
  a block in the LLVM function that calls this iterator. Reuse the code for repeated transfers to
  the same block. Two handlers with the same name in different scopes have distinct blocks.

When the iterator returns status 0, the `for` statement loads `%stop_code` and branches with a
`switch`:

```llvm
for.done:
  %code = load i32, ptr %stop_code
  switch i32 %code, label %for.bad_stop [
    i32 0, label %for.after          ; the iterator finished, or break
    i32 1, label %when.empty         ; a handler around the for statement
    i32 2, label %return.normal      ; return from the routine with status 0
  ]
```

The `switch` includes one case for every stop code the body function can store:

- For a target in the function holding the `for` statement, the case branches to that target. The
  target is a handler body block or, in the routine itself, a block that executes `ret i32 s`. Here
  `ret` returns from the function.
- For a destination further out, the case branches to a stop block in the enclosing body function.
  That block stores the enclosing loop's code for the destination and returns 1. For example, the
  inner loop's code 1 can mean "return normally" while the outer loop's code 1 selects a handler. If
  the outer loop assigned code 2 to normal return, its stop block stores 2. Copying 1 would run the
  wrong handler.
- The default block `%for.bad_stop` contains `unreachable`, an LLVM instruction that tells LLVM
  control never reaches that block. Only this routine's generated code writes to `%stop_code`.

Step 5 resets `%stop_code` to `0` before every iterator call. When a `for` statement runs inside a
`while` loop, a stop code from an earlier pass would otherwise stay in `%stop_code` and run again
when the iterator finishes normally on the next pass.

Only the body function that belongs to a `for` statement writes its nonzero stop codes. The iterator
sees only next or stop, and its own signals bypass this switch entirely.

### Why an iterator ends exactly once

An iterator ends by returning in three cases: it finishes, it signals, or its body function returns
1 for stop. A function call returns once, so the iterator ends exactly once in every case. After the
body function returns 1 for stop, no further code in the iterator runs, so the iterator cannot yield
again or signal. Because CLU has no `finally` clauses or destructors and the garbage collector
reclaims the iterator's objects, returning is all the cleanup an iterator needs.

When control leaves several nested `for` statements at once, such as a `return` from an inner `for`
statement, each body function stops its own iterator, innermost first, as the calls return down the
stack.

## Nested and recursive iterators

An iterator can run another iterator in a `for` statement and yield from its loop body:

```clu
evens = iter (n: int) yields (int)
    for i: int in count(n) do
        if i // 2 = 0 then
            yield (i)
        end
    end
end evens
```

Here `yield (i)` runs inside the body function for `evens`'s `for` statement. It loads `evens`'s own
`%body` and `%env` from entries 2 and 3 of its environment and calls `evens`'s caller's body
function. If that caller's body function returns 1 for stop, the `yield` stops `count` with the stop
code meaning "return from `evens` with status 0". `count` returns status 0 to `evens`. `evens` reads
the stop code and returns status 0 to its caller. The caller's `for` statement then branches on its
own stop code.

Recursive iterators, such as one that yields the leaves of a tree, work the same way. Each active
call has its own stack frame and environment. Each level of recursion adds at least two calls, the
iterator and the body function of its `for` statement. An item from depth `d` passes through at
least `2d` calls, so yielding it costs the same as a call chain of the same length. Deep recursion
overflows the stack as a recursive procedure does.

## Semantic analysis

The semantic tree already records each iterator's yield types. Add `for` and `yield` statements and
enforce the following rules during semantic analysis.

- `yield` appears only inside an iterator. It supplies one value per declared yield type, and each
  value's type is included in the corresponding yield type (§11.8).
- `return` in an iterator carries no values (§11.7).
- Only a `for` statement can call an iterator, and a `for` statement can call only an iterator
  (§11.5.2).
- A `for` statement has one loop variable per yielded value, and each variable's type includes its
  yielded type (§11.5.2). In the `decl` form, the variables must be new names local to the `for`
  statement. In the `idn` form, the variables must already be declared.
- An `idn` form names each variable at most once, as in multiple assignment (§9.2.2). The manual
  does not state this rule for `for`, but a `for` statement cannot assign two yielded values to the
  same variable.
- `break` and `continue` in a loop body target the innermost enclosing loop, as they do for `while`.

A `for` statement is a scoping unit starting at `for` (§8.1), and a variable's scope begins at its
declaration (§8.2.1). As a result, a `decl` form's loop variables are in scope, though
uninitialized, inside the iterator's argument expressions. For example,
`for x: bool in it(false cand x) do` is legal because `cand` never evaluates `x`. An equate at the
start of the loop body is in scope across the entire scoping unit (§8.3), including the loop
variables' types and the iterator's arguments.

Inside a cluster, an iterator is an operation like a procedure. It can take `cvt` arguments, and if
it is the first operation of the cluster to run, it initializes the cluster's own variables (§13.3,
§13.5).

When resolving the heading, retain a `cvt` flag for each yield position for use inside the iterator.
The caller-visible signature alone cannot distinguish `cvt` from an explicit cluster type. Reuse
`process_result` to check the expression against the representation type and insert the conversion
in the typed `yield` for each flagged position. For example, with `rep = int` and `yields (cvt)`,
the body can write `yield (1)` and the loop receives a value of the cluster type.

An iterator whose items have no values omits the `yields` clause (§13.2), and a `for` statement
invokes it as `for in it() do ... end`. Although `clu_grammar.bnf` writes brackets around the
variable list as literal tokens, the manual's examples omit them. The brackets mark the variable
list as optional.

Keep `for` and `yield` in the semantic tree. Desugar their argument and yield expressions and the
loop body as usual, so buffer sizing sees every call introduced by desugaring.

## Iterator values

An `itertype` value points to a canonical
[`{entry, inst}` record](type-parameters.md#calling-conventions-and-routine-values).
In `for i: int in choose()(n) do ... end`, the caller evaluates `choose()` once, saves the
record and then evaluates `n` (§9.3). It loads both fields and calls
`entry(out, body, env, inst, word(n))`. An ordinary iterator's entry is an adapter and its
`inst` is null. A generic iterator's entry uses its own instance. The loop supplies a fresh
environment on each invocation, so the iterator value never captures a running loop.

## Built-in iterators in libcluck

A built-in iterator in libcluck is a C++ function with C linkage using the same calling convention:

```cpp
/* int$from_to: itertype (int, int) yields (int) */
extern "C" uint32_t CLU_RT_int_from_to(clu_slot * /* out */, clu_body body, void *env,
                                       int64_t from, int64_t to)
{
    for (int64_t i = from; i <= to; ++i) {
        clu_slot item;
        item.i = i;
        if (body(env, &item) != CLU_RT_NEXT) {
            return CLU_RT_NORMAL;
        }
        if (i == to) {
            break;
        }
    }
    return CLU_RT_NORMAL;
}
```

`clu_body`, `CLU_NEXT`, and `CLU_STOP` come from `clu/abi.h`, where `CLU_NEXT` is `0` and `CLU_STOP`
is `1`. The built-in iterators work adds `CLU_RT_NEXT` and `CLU_RT_STOP` to `runtime/src/outcome.h`.
They take their values from `CLU_NEXT` and `CLU_STOP`, as `CLU_RT_NORMAL` takes its value from
`CLU_NORMAL`. Breaking before the increment when `i == to` keeps `++i` from overflowing if `to` is
the largest `int`.

Three runtime rules apply to libcluck iterators:

- **No C++ exceptions.** The body function is generated code and never throws a C++ exception, so a
  libcluck iterator does not need to catch one.
- **Garbage collection.** Both the environment and the `item` slot are on the stack, which the
  garbage collector scans.
- **Mutation during iteration.** A libcluck iterator must not hold a raw pointer into a mutable CLU
  object across a call to `body` if the loop body can modify that object. For example,
  `array$elements` must not keep a pointer to an array's element storage across `body(...)`, because
  `addh` inside the loop body can reallocate and move that storage.

The built-in iterators work determines each iterator's behavior from Appendix II. Every built-in
iterator has a libcluck function, which iterator values and native code use.

### Inline iterators

LLVM can't inline a libcluck iterator, so each item costs a call through the body pointer and, for
`elements`, a call to fetch it. When a `for` statement names `int$from_to`, or `elements` or
`indexes` of an array or sequence, code generation calls a private copy of the iterator that it emits
into the module (`src/codegen/inline_iterator.rs`). The copy uses the same calling convention at
every optimization level. At `-O0` the iterator and loop body remain separate functions. At the
default `-O2`, LLVM can inline both into the enclosing routine and unroll the loop.

- A copy must behave exactly like its libcluck function. `array$elements` fixes its indexes at entry
  and reloads the low bound, size and storage for every item, because the body can change them.
- Copies read `RuntimeArray` directly. `runtime/src/array_internal.h` asserts the offsets they use,
  so an object file and the libcluck it links with must agree on that layout.
- `elements` of an array whose element type is a type parameter still calls libcluck, because only
  the array knows how wide its elements are.

## Native iterators

[Native iterators](native-abi.md#a-native-iterator) take `clu_body`, `CLU_NEXT`, and `CLU_STOP`
from `clu/abi.h`. A [generic native iterator](native-abi.md#generic-native-routines) takes
`const clu_instance *inst` after `env`. The body function still takes just the environment
and the yielded slots.

When C drives a CLU iterator, the C body acts as the body of a `for` statement. To leave the loop
on an error, it saves the error in its environment and returns `CLU_STOP`. The iterator returns
`CLU_NORMAL` and the C caller handles the saved error. If a native iterator forwards items from
an inner iterator, it must remember an outer stop and stop both loops. A normal return from the
inner iterator alone cannot tell it whether the outer body asked to stop.

Before the loop body runs, the generated body function applies the
[native value checks](native-abi.md#checking-the-boundary) to each item. Direct, generic
and indirect calls all normalize booleans and abort on invalid reals or missing required
pointers. A native iterator that holds a resource, such as an open file, must release it
before it returns, whether it finished normally or the body function returned stop.

## Worked example

Here `first_over` calls the iterator `count` and returns once `count` yields an item above `limit`:

```clu
count = iter (n: int) yields (int)
    i: int := 1
    while i <= n do
        yield (i)
        i := i + 1
    end
end count

first_over = proc (n, limit: int) returns (int) signals (none)
    for x: int in count(n) do
        if x > limit then
            return (x)
        end
    end
    signal none
end first_over
```

`first_over`'s statuses are `0` for normal return, `1` for `failure`, and `2` for `none`. In the IR
below, `getelementptr` computes the address of an entry in `%env`. This example shortens names for
readability, omits declarations, and leaves out the overflow check on `i + 1`.

```llvm
define i32 @count(ptr %out, ptr %body, ptr %env, i64 %n.arg) {
entry:
  %n = alloca i64, align 8
  store i64 %n.arg, ptr %n
  %buf = alloca [1 x i64], align 8   ; the yield uses one slot
  %i = alloca i64, align 8
  store i64 1, ptr %i
  br label %whilecond

whilecond:
  %i.1 = load i64, ptr %i
  %n.1 = load i64, ptr %n
  %more = icmp sle i64 %i.1, %n.1
  br i1 %more, label %whilebody, label %whileexit

whilebody:                           ; yield (i)
  %i.2 = load i64, ptr %i
  store i64 %i.2, ptr %buf
  %next = call i32 %body(ptr %env, ptr %buf)
  %stop = icmp ne i32 %next, 0
  br i1 %stop, label %yield.stop, label %yield.next

yield.stop:                          ; the for statement wants no more items
  ret i32 0

yield.next:                          ; i := i + 1
  %i.3 = load i64, ptr %i
  %i.4 = add i64 %i.3, 1
  store i64 %i.4, ptr %i
  br label %whilecond

whileexit:                           ; the end of the body: count has finished
  ret i32 0
}

define i32 @first_over(ptr %out, i64 %n.arg, i64 %limit.arg) {
entry:
  %n = alloca i64, align 8
  store i64 %n.arg, ptr %n
  %limit = alloca i64, align 8
  store i64 %limit.arg, ptr %limit
  %buf = alloca [1 x i64], align 8
  %x = alloca i64, align 8           ; the loop variable
  %stop_code = alloca i32, align 4
  %env = alloca [5 x ptr], align 8   ; stop code, %out, limit, n, x
  %n.1 = load i64, ptr %n            ; count's argument
  store ptr %stop_code, ptr %env
  %env.1 = getelementptr ptr, ptr %env, i64 1
  store ptr %out, ptr %env.1
  %env.2 = getelementptr ptr, ptr %env, i64 2
  store ptr %limit, ptr %env.2
  %env.3 = getelementptr ptr, ptr %env, i64 3
  store ptr %n, ptr %env.3
  %env.4 = getelementptr ptr, ptr %env, i64 4
  store ptr %x, ptr %env.4
  store i32 0, ptr %stop_code
  %st = call i32 @count(ptr %buf, ptr @first_over.for.0, ptr %env, i64 %n.1)
  switch i32 %st, label %bad_status [
    i32 0, label %for.done
    i32 1, label %call.failure
  ]

for.done:                            ; count has returned
  %code = load i32, ptr %stop_code
  switch i32 %code, label %for.bad_stop [
    i32 0, label %for.after
    i32 1, label %return.normal
  ]

return.normal:                       ; the body already put x in %out
  ret i32 0

for.after:                           ; signal none
  ret i32 2

call.failure:                        ; the implicit handler passes failure on
  %message = load ptr, ptr %buf
  store ptr %message, ptr %out
  ret i32 1

for.bad_stop:
  unreachable

bad_status:
  call void @CLU_RT_bad_status(i32 %st)
  unreachable
}

define private i32 @first_over.for.0(ptr %env, ptr %values) {
entry:
  %stop_code = load ptr, ptr %env
  %env.1 = getelementptr ptr, ptr %env, i64 1
  %out = load ptr, ptr %env.1
  %env.2 = getelementptr ptr, ptr %env, i64 2
  %limit = load ptr, ptr %env.2
  %env.3 = getelementptr ptr, ptr %env, i64 3
  %n = load ptr, ptr %env.3
  %env.4 = getelementptr ptr, ptr %env, i64 4
  %x = load ptr, ptr %env.4
  %item = load i64, ptr %values
  store i64 %item, ptr %x
  %x.1 = load i64, ptr %x
  %limit.1 = load i64, ptr %limit
  %over = icmp sgt i64 %x.1, %limit.1
  br i1 %over, label %then, label %ifcont

then:                                ; return (x)
  %x.2 = load i64, ptr %x
  store i64 %x.2, ptr %out           ; first_over's result
  br label %stop.return.normal

stop.return.normal:                  ; stop code 1: first_over returns normally
  store i32 1, ptr %stop_code
  ret i32 1

ifcont:                              ; the end of the body: next item
  ret i32 0
}
```

For the procedure `first_over`, locals begin at entry 2. The parameters `limit` and `n` come first
in name order, followed by `x` from the loop scope. Code generation includes `n` even though the
loop body never reads it.

| Call               | What happens                                                                                                                                                                                                                                                                         | Result          |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------- |
| `first_over(5, 2)` | `count` yields 1 and 2, and the body function returns 0 each time. When `count` yields 3, the body function stores 3 in `first_over`'s `%out`, stores stop code 1, and returns 1. `count` returns status 0 at `yield.stop`. `first_over` branches on stop code 1 to `return.normal`. | Returns 3.      |
| `first_over(2, 5)` | `count` yields 1 and 2, and the body function returns 0 each time. `count` reaches `whileexit` and returns status 0. The stop code is still 0, so `first_over` branches to `for.after`.                                                                                              | Signals `none`. |
| `first_over(0, 5)` | `count` yields no items and returns status 0. The body function never runs.                                                                                                                                                                                                          | Signals `none`. |

## Implementation order

1. Extract the function-state handling from record helpers and extend routine declarations to cover
   iterators. Each change can be tested independently before adding new statements.
2. Lex and parse `yield`, check and convert its values, desugar the expressions, then generate the
   call to the body function. Test with a callback that asks for the next item or stops.
3. Implement the `decl` form of `for` with capture, next, break and stop dispatch. Include `exit`,
   exceptions caught by outer handlers and implicit failure from the start. An addition inside two
   nested loops can overflow and must stop both iterators to reach a handler outside them.
4. Use the same dispatch for explicit routine returns and signals, including through nested loop
   bodies. Verify that a stopped `yield` inside a loop ends the enclosing iterator. Until these
   transfers are supported, report a compile error for them.
5. Add the `idn` form using existing bindings, then implement the built-in iterators in libcluck.

## Tests to plan for

Check that a failed nested emission restores the enclosing state by continuing to generate code with
the same context. Check that declarations with matching LLVM types but conflicting yield or signal
types are rejected. Compile a loop with several locals and same-named variables in different
handlers repeatedly to check that the environment layout is stable.

Use execution tests to check the following cases.

- A forward call to an iterator and a call to a cluster iterator in a different file. Include a
  signal with more payload slots than the iterator yields.
- A nested loop where the inner and outer loops assign different codes to normal return. Exercise
  both the return and a transfer to the other destination, checking which handler runs.
- An addition that overflows inside two nested loops. Both iterators stop. A handler outside both
  loops runs once. Without it the enclosing routine signals
  `failure("unhandled exception: overflow")`.
- An iterator that yields two items with zero values and finishes. The loop body runs twice.
- `yield (f(), g())` where `g` signals after `f` has had a side effect. The loop body does not run,
  and a handler around the `for` statement catches the iterator's `failure`.
- An exception raised and caught inside the loop body. The iterator continues to its next item.
- An exception and an `exit` both caught by the same handler outside the `for` statement. The
  handler runs once with the right values, and code after the `yield` in the iterator never runs.
- A `for` statement inside a `while` loop. On the first pass, the loop body runs `exit` to a handler
  attached to the `for` statement. On the second pass, the iterator finishes normally. The handler
  runs once. This catches a stop code not reset before each call.
- `return (f())` inside a loop body where `f` signals and a handler inside the loop body catches it.
  The iterator continues to its next item. This catches a body function that stops before evaluating
  the return expressions.
- An iterator with an `others` handler around its `yield` whose caller leaves the `for` statement
  early. The handler does not run.
- The `idn` form of `for` and a loop body that assigns a variable of the enclosing routine. Both
  variables keep their values after the `for` statement, including when the iterator yields no
  items.
- A record operation, such as `=` on two records, whose first use in the module is inside a loop
  body.
- `return` from two nested `for` statements, tested inside both a procedure and an iterator.
- A `yield` inside a loop body inside an iterator whose caller runs `break`. Both iterators stop,
  and the code after the outer `for` statement runs once.
- A recursive iterator whose caller stops it partway through.
- An iterator's own signal and an exception raised in the loop body, both caught by handlers
  attached to the `for` statement.

## Rejected alternatives

**LLVM coroutines.** LLVM can split an iterator into a resumable state machine. Each `for` statement
would heap-allocate the coroutine frame unless LLVM's optimizer proved the allocation unnecessary.
The optimizer cannot prove that for an iterator in another object file or in libcluck. The JIT tests
run no LLVM optimization passes today, so each would need coroutine passes. IR snapshots would show
pre-split IR rather than the code that runs. libcluck iterators also cannot be LLVM coroutines, so
`for` statements would still need a second calling convention for them.

**A hand-written state machine.** Code generation would move every variable live across a `yield`
into a frame and turn each `yield` into a resume point, including yields inside nested loops,
handlers, and `for` statements. That repeats LLVM's coroutine transform by hand and still requires a
frame for every active iterator.

**Open, next, and close functions.** This is the same state machine exposed through C. Every
libcluck and native iterator would have to store its iteration state in an object between calls, and
every `for` statement would have to call close on every path out of the `for` statement.

**Returning the stop code as the iterator's status.** Stop codes and the iterator's own signals
would share the status numbering and collide. The iterator would also depend on its caller's branch
targets.

**Passing exceptions from the loop body through the iterator.** The iterator's handlers would catch
exceptions raised in the caller's loop body. That violates the manual's rule that an exception goes
to a handler around the statement that raised it (§12.2).

**One frame struct for all a routine's variables.** Passing a single pointer to a struct containing
every variable of the routine would require a layout pass before code generation and would change
how code generation stores every variable. Passing the addresses of variables in scope reuses the
existing `alloca`s and scope stack.
