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

Every compiled iterator and every libcluck iterator uses this signature:

```llvm
define i32 @name(ptr %out, ptr %body, ptr %env, <the iterator's arguments>)
```

Here `i32` is a 32-bit integer and `ptr` is a pointer.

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
  share it in `exceptions.md`. Buffer sizing counts a `yield` of `n` values the same as a call
  returning `n` values.
- **Type conversions.** Each yielded value must have a type included in the declared yield type
  (§11.8). Like `return`, `yield` converts each value to the declared type before storing it in a
  slot. In a cluster operation declaring `yields (cvt)`, the expression has the representation type
  and `yield` converts it to the cluster's word, as `returns (cvt)` does (§13.3).
- **Exceptions in yield expressions.** Because the iterator evaluates every yield expression before
  calling `%body`, any exception from those expressions is raised in the iterator before the loop
  body runs. The iterator's own handlers or its implicit handler catch it.
- **Stopping on yield.** When `%body` returns 1, `%yield.stop` returns status 0 from the iterator,
  like a `return` with no values. Nothing else in the iterator runs, including its handlers. A
  `yield` is not a raise site, so nothing in the loop body can reach a handler inside the iterator.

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
2. Evaluate the iterator's arguments, `a` and `b`, from left to right, as for any call.
3. Compile `body` into a new body function, described below.
4. Fill the environment array that the body function reads.
5. Store `0` into the `for` statement's stop code variable.
6. Call the iterator with the current function's outcome buffer, the body function, the environment,
   and the evaluated arguments. Branch on the returned status with `switch`, a multi-way branch, as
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
| The rest | The address of every local variable in scope, including the loop variables, and of every variable belonging to handlers around the `for` statement. |

Own variables are module globals, so the body function accesses them as globals without putting them
in the environment.

Only the routine's own body functions read its environment, so the layout is private to code
generation. The iterator treats `%env` as an opaque pointer and passes it unchanged to the body
function.

In both the `decl` and `idn` forms of `for`, the loop variables are allocated on the enclosing
function's stack. The body function writes each item into them through their addresses in the
environment, so assignments made by the `idn` form remain visible after the `for` statement ends.

### Inside the body function

The body function's entry block loads the environment and the yielded item:

1. Load every address from `%env`.
2. Add each local variable to the body function's scope under its original name, so ordinary code
   inside the loop body reads and writes enclosing variables. Do not add handler variables to scope.
   They are not in scope inside the loop body, and two handlers may reuse the same variable name.
   Put their addresses only into the handler frames rebuilt for the body function.
3. Load each value of the item from `%values`, convert it to the matching loop variable's declared
   type, and store it into that variable. Because a loop variable's type only needs to include its
   yield type (§11.5.2), a variable declared `any` can hold a yielded `int`. This conversion matches
   how `yield` converts to the yield type and how assignment converts to a variable's type. Until
   cluck implements `any`, inclusion means equality, so no conversion code runs yet.

Code generation sizes each function's outcome buffer from the calls and `yield` statements in that
function. The enclosing function's buffer does not count statements inside its loop bodies. It does
count each `for` statement's argument expressions and the call to the iterator. That call needs room
for `failure` and for any values carried by the iterator's declared signals.

Code generation compiles the body function in the middle of compiling the enclosing function, in the
same way `emit_helper` in `src/codegen/mod.rs` compiles record helpers. It saves the builder's
insert position, the scope, loop, and handler stacks, and the outcome buffer, and restores them on
every exit path, including errors. As with a failed helper, code generation deletes a body function
that fails to compile so the module stays valid.

### Leaving the loop body

Statements inside a body function compile normally unless control transfers outside the body
function. LLVM cannot branch from one function into another. Aside from `continue` and `break` for
this `for` statement, every transfer to an outside target stops the iterator. The body function
stores a stop code and returns `1`.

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

Code generation creates one block inside the body function for each outside target:

- The block for this `for` statement's `continue` returns `0`.
- The block for this `for` statement's `break` returns `1`.
- The block for any other outside target stores that target's stop code and returns `1`.

Inside the body function, the loop stack and handler stack point to these blocks, so
`branch_to_loop` in `src/codegen/statement.rs` and exception landing blocks work unchanged.
`caller_buffer` and `return_status` in `src/codegen/outcome.rs` assume today that the current LLVM
function is the CLU routine. Inside a body function, they instead read the routine's `%out` from the
environment and stop with a "return with status `s`" stop code rather than emitting `ret`. Because
the first use of a record operation inside a loop body invokes `emit_helper` to build a separate
helper function, `emit_helper` must save and clear this body-function state too.

### Stop codes

A **stop code** identifies where control goes after the iterator returns status 0:

- `0` means continue after the `for` statement, either because the iterator finished or because the
  loop body ran `break`.
- Code generation numbers every other target in the routine starting at `1` in the order it first
  needs them. Each target is either a handler body or "return from the routine with status `s`".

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
- If the `for` statement is inside an outer body function and a stop code's target lies further out,
  the case branches to the outer body function's stop block for that stop code. That block stores
  the stop code in the outer `for` statement's variable and returns 1. Each enclosing body function
  passes the stop code outward by one level.
- The default block `%for.bad_stop` contains `unreachable`, an LLVM instruction that tells LLVM
  control never reaches that block. Only this routine's generated code writes to `%stop_code`.

Step 5 resets `%stop_code` to `0` before every iterator call. When a `for` statement runs inside a
`while` loop, a stop code from an earlier pass would otherwise stay in `%stop_code` and run again
when the iterator finishes normally on the next pass.

Stop codes never cross routine boundaries. A routine's body functions write only to the stop codes
of that routine's `for` statements.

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

The semantic tree gains three nodes: an iterator routine with its `yields` types, a `for` statement,
and a `yield` statement. Semantic analysis enforces these rules:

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

An iterator whose items have no values omits the `yields` clause (§13.2), and a `for` statement
invokes it as `for in it() do ... end`. Although `clu_grammar.bnf` writes brackets around the
variable list as literal tokens, the manual's examples omit them. The brackets mark the variable
list as optional.

Nothing in iterators or `for` statements needs desugaring.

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
iterator runs in libcluck. Code generation does not expand any built-in iterator inline.

## Native iterators

`native-abi.md` specifies native iterators. A native iterator is a C function with the same
signature as a libcluck iterator, and it takes `clu_body`, `CLU_NEXT`, and `CLU_STOP` from
`clu/abi.h`.

Because the compiler cannot verify native code, the body function checks each `real` and `bool` that
a native iterator yields, as a call checks a native procedure's results. A native iterator that
holds a resource, such as an open file, must release it before it returns, whether it finished
normally or the body function returned stop.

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
  %env = alloca [5 x ptr], align 8   ; stop code, %out, n, limit, x
  %n.1 = load i64, ptr %n            ; count's argument
  store ptr %stop_code, ptr %env
  %env.1 = getelementptr ptr, ptr %env, i64 1
  store ptr %out, ptr %env.1
  %env.2 = getelementptr ptr, ptr %env, i64 2
  store ptr %n, ptr %env.2
  %env.3 = getelementptr ptr, ptr %env, i64 3
  store ptr %limit, ptr %env.3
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
  %n = load ptr, ptr %env.2
  %env.3 = getelementptr ptr, ptr %env, i64 3
  %limit = load ptr, ptr %env.3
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

Because `first_over` is a procedure rather than an iterator, its environment omits entries 2 and 3
for `%body` and `%env`. Its in-scope variables `n`, `limit`, and `x` begin at entry 2. Code
generation includes every variable in scope, so `n` is in `%env` even though the loop body does not
read it.

| Call               | What happens                                                                                                                                                                                                                                                                         | Result          |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------- |
| `first_over(5, 2)` | `count` yields 1 and 2, and the body function returns 0 each time. When `count` yields 3, the body function stores 3 in `first_over`'s `%out`, stores stop code 1, and returns 1. `count` returns status 0 at `yield.stop`. `first_over` branches on stop code 1 to `return.normal`. | Returns 3.      |
| `first_over(2, 5)` | `count` yields 1 and 2, and the body function returns 0 each time. `count` reaches `whileexit` and returns status 0. The stop code is still 0, so `first_over` branches to `for.after`.                                                                                              | Signals `none`. |
| `first_over(0, 5)` | `count` yields no items and returns status 0. The body function never runs.                                                                                                                                                                                                          | Signals `none`. |

## Tests to plan for

IR snapshots alone cannot verify that a loop body ran the right number of times. The iterator
tickets should add execution tests for these cases:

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

## Left to other work

- **Iterator values.** An `itertype` value is a pointer to an iterator, and a `for` statement calls
  it with the same calling convention. This belongs with the procedure values work.
- **Type parameters.** A parameterized iterator follows whatever convention the type parameter work
  chooses for parameterized procedures.

## Rejected alternatives

**LLVM coroutines.** LLVM can split an iterator into a resumable state machine. Each `for` statement
would heap-allocate the coroutine frame unless LLVM's optimizer proved the allocation unnecessary.
The optimizer cannot prove that for an iterator in another object file or in libcluck. cluck runs no
LLVM optimization passes today, so every compilation and JIT test would need coroutine passes. IR
snapshots would show pre-split IR rather than the code that runs. libcluck iterators also cannot be
LLVM coroutines, so `for` statements would still need a second calling convention for them.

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
