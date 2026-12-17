# Type Parameters in cluck

This design covers how cluck will compile parameterized procedures, iterators, and clusters (§13.4).
Section numbers refer to the [CLU reference manual](../clu_docs/clu_reference_manual.pdf).

## One shared body

Cluck compiles one shared body for each parameterized procedure, iterator, or cluster operation.
An extra argument, `%inst`, points to an instance holding the type descriptors, constant values,
required operations, and `own` storage for one choice of parameters.

Sharing code keeps separate compilation working (§4). A caller can compile against a `.spc`
interface before the implementation exists, and the ordinary host linker still links objects and
archives. Compiling a separate copy for each set of parameters would let the body call type
operations directly, but it would require access to the body at the call site or another code
generation pass at link time.

Suppose a procedure `f[t](n)` calls `f[array[t]](n - 1)` only when `n > 0`. Cluck reads
"arbitrary recursion" (§3.2) as allowing recursive calls that change type parameters, and
[Portable CLU](#sharing-and-constructing-instances) accepts and runs this example too. Starting
at `f[int](2)`, execution stops after three calls. An ahead-of-time specializer tracing every
reachable call would keep wrapping another `array` around `t` forever.

Cluck still checks parameter substitution (§13.4) at compile time. The trade-off for sharing code
is a lookup on first use and an indirect call for each required operation. Generic calls also
convert arguments to words, and generic bodies read type descriptors to pick the width of slot
loads and stores. Once created, each distinct instance lives until program exit.

## Example

Here is `max`, called as `max[int](7, 42)` from another module.

```clu
max = proc [t: type] (a, b: t) returns (t)
    where t has lt: proctype (t, t) returns (bool)
    if a < b then return (b) else return (a) end
end max
```

Cluck desugars `a < b` to `t$lt(a, b)` and emits one shared body for `max`. That body loads the
routine in slot 0 of `%inst`'s operation table and calls it indirectly.

When compiling the caller against `max.spc`, cluck checks that `int$lt` has type
`proctype (int, int) returns (bool)`. It rejects `max[bool]` at this point because `bool` has
no `lt`.

On first use, the caller asks libcluck for the `max[int]` instance with `int`'s type descriptor
and `int$lt`. It passes that instance along with the words `7` and `42` to the shared body. The
comparison returns true, so `max` writes `42` into slot 0 of the caller's outcome buffer and
returns status 0.

## Static checking and `where` clauses

A parameter is either `type` or a compile-time constant of `int`, `real`, `bool`, `char`,
`string`, or `null` (§13.4). Cluck checks the number, order, and types of the actuals and
substitutes them into the signature. For a formal `n: int`, the body reads `n` from `%inst` and
can forward it as `p[n]`. Section 8.3.2 forbids calling an operation on a formal inside a constant
expression, so cluck rejects `p[n + 1]`. The body can still compute `n + 1` at run time.

Cluck checks each body once when compiling its module, even if nothing instantiates it. Inside
the body, a type parameter has only the operations named by its `where` clause, either directly
with `has` or through a type set with `in`. Cluster routines can declare their own parameters and
add restrictions. For example, when a caller selects `set[t]$similar`, cluck checks the extra
requirement for `t$similar`. Routine signatures must match exactly, except that signal order does
not matter (§7.14).

A restriction naming a parameterized operation must supply its parameters (§13.4). Those
`op_name` constants can use a non-type formal like `n`, but cannot contain a type parameter or
the type variable bound by a type set. A data abstraction cannot restrict itself directly or
indirectly through `op_name` constants.

## Calling conventions and routine values

Direct calls to ordinary compiled routines, libcluck, and native routines keep today's typed
signatures, as described in [exceptions](exceptions.md), [iterators](iterators.md), and
[native ABI](native-abi.md). Generic entries and calls through CLU routine values, including
`where` operations, pass one `i64` per argument. Two-argument generic signatures look like this.

```llvm
declare i32 @generic_proc(ptr %out, ptr %inst, i64 %a, i64 %b)
declare i32 @generic_iter(ptr %out, ptr %body, ptr %env, ptr %inst, i64 %a, i64 %b)
```

Generic and indirect calls convert arguments with `encode_word` and `decode_word` in
`src/codegen/builtin.rs`. A generic iterator keeps its `%inst` separate from the caller's
`%body` and `%env`, so the loop body keeps its `(ptr %env, ptr %values)` signature. A loop inside
a generic routine captures the enclosing routine's `%inst` in the `%env` struct built by
`src/codegen/for_loop.rs`.

Each routine value, whether a `proctype` or an `itertype`, is a pointer to a canonical
`{entry, inst}` record. An ordinary routine pairs a small adapter with `inst = null`. A generic
routine pairs its shared entry with its instance.

Suppose `apply[real](f, x)` calls `f(x)`. The body loads `entry` and `inst` from `f` and calls
`entry` with that instance and the bits of `x`. If `f` is an ordinary procedure, its adapter
reinterprets the word as a `double` before making the typed call. If `f` is `id[real]`, its
shared body takes the word directly.

Routine identity for `=` and `similar`, defined in Appendix II.13, stays one pointer comparison
across files. Ordinary CLU routines export a static record from their defining object file.
Unparameterized built-ins and native routines used as values share one `linkonce_odr` record per
routine. Addresses identify routines, so these records must never have `unnamed_addr`. For
parameterized routines and operations of constructed types, libcluck returns the same record
whether code names `array[int]$fetch` directly or gets it through `array[t]$fetch` with
`t = int`.

## Type descriptors and operation tables

Results, yields, signals, and fields keep their 8-byte `clu_slot` layout. A `bool`, `null`, or
`char` defines only the first byte. Generic code checks the type descriptor to load either one
byte zero-extended to `i64` or eight bytes, and stores the matching width. Cluster values always
use a full word, including `cvt` results even when `rep = bool`. Payloads of `oneof` and
`variant` always use a full word as well.

Type descriptors also give the element size for `array[t]` and `sequence[t]` and tell libcluck
whether storage can hold pointers. Cluster words always require GC scanning. Libcluck allocates
scanned storage with `GC_MALLOC` and pointer-free storage with `GC_MALLOC_ATOMIC`.

When compiling either a `.spc` file or the defining module, cluck expands type sets, rejects
conflicting signatures for the same operation, and drops duplicates. A cluster routine reuses
the slots it inherits from its cluster. Cluck orders slots by formal position with cluster
parameters first, then by ASCII operation name, and then by canonical `op_name` constants.
It identifies forwarded formals by position. The body loads each routine pointer by a fixed index.

Callers fill `where` slots when creating an instance. A caller supplies concrete operations,
forwards slots from an enclosing `%inst`, or derives operations for constructed types from their
component operations. Supporting this requires extending built-in lookup to handle cluster
components and implementing missing collection operations such as `array[t]$copy`.

Cluck checks operations inside a body at compile time, but builds their instances on first use.
In Figure 7 of §13.4, `list[t]$similar` calls `rep$similar`, which in turn needs
`list[t]$similar` for the tail. By that point the first instance already exists and libcluck
reuses it. Building both operation tables up front would loop forever.

Each parameterized cluster exports a function that finds or creates its instance, which keeps
`rep` and the cluster's `own` layout private. For `set[array[t]]`, the caller supplies the type
descriptor for `array[t]` and its `equal` operation. Additional restrictions declared on a
cluster operation belong to that operation's instance.

## Symbols, interning, and `own` storage

Each generic symbol includes a fingerprint of its public interface. With sample hashes, those
symbols look like `CLU_gproc_max$a1b2c3d4e5f60718` for a procedure,
`CLU_gtype_set$9f8e7d6c5b4a3210` for a cluster instance function, and
`CLU_giter_set$elements$0123456789abcdef` for a cluster iterator. Actual parameters stay out of
the symbol, so `max[int]` and `max[real]` reference the same entry.

The fingerprint covers the internal ABI version, parameter kinds and positions, the enclosing
cluster's parameters and restrictions, the public signature, and the ordered operation slots with
their signatures. Cluck sorts signals by name and identifies cluster types in signatures by name
and actuals. Instantiating a cluster references its fingerprinted symbol, so adding an unrelated
operation to a cluster leaves the symbols of routines that only accept its values unchanged.

Semantic analysis and libcluck use the same canonical keys. Scalar actuals carry a type tag.
Reals compare by IEEE 754 bits after normalizing `-0.0` to `0.0` (Appendix II.4), and strings
compare by byte length and content. Structural types expand aliases and sort fields and signals.

Libcluck supplies static descriptors for primitive types. Each module that uses an
unparameterized cluster or foreign type emits a `linkonce_odr` descriptor keyed by its declared
type identity. The native descriptor's display name is only for diagnostics.

Libcluck interns type descriptors, instances, and routine records on demand. A rooted, GC-scanned
table returns the same instance for the same definition, ordered typed actuals, and enclosing
cluster instance. Each instance has a fixed header with pointers to its arguments, operation
table, enclosing cluster instance when one exists, and private block, plus an initialization flag.

### Private storage and caches

The defining module determines the size of each private block. On first entry, a procedure,
iterator, or cluster operation asks libcluck for GC-scanned storage for its `own` variables and
any caches that depend on its parameters. For example, the recursive `f[t]` above needs cache
slots for `array[t]` and `f[array[t]]` even if it declares no `own` variables. The caller still
needs only `f.spc`. Each slot starts empty and fills when execution reaches that use. Concrete
uses such as `f[int]` cache their instances in module-private globals.

### Allocation and initialization

Any lookup that can allocate is a raise site, including taking a parameterized routine as a
value. Interning helpers and cluster instance functions use the
[status and outcome buffer convention](exceptions.md). On allocation failure they return
`CLU_FAILURE` with the message `"out of memory"` in slot 0. Code generation reserves that slot
even for an expression that only takes a routine value. Libcluck publishes a record only when all
its fields are valid, with the private block pointer still null until first entry. Callers cache
only successful lookups, so a failed lookup can be retried.

Own variables follow §13.5. For example, `c[int]$q[1]` and `c[int]$q[2]` share the cluster's
private block and initialization flag, while each routine instance has a separate block and flag.
Before claiming its flag, the routine makes sure all required cluster and routine blocks exist,
even for variables without initializers. If allocating a block fails, the call signals
`failure("out of memory")` and leaves the routine flag clear so a later call can retry. Once
storage exists, the routine claims its flag and runs cluster initializers before routine
initializers, just as `src/codegen/routine.rs` does today. Taking a routine as a value runs no
initializers.

Locals of type `t` and `own` variables need an initialized bit wherever the compiler cannot prove
assignment. An unset read signals `failure("uninitialized variable")` (§§8.2.1, 13.5) before the
value can be used, including as a routine pointer. Today an unset `own` integer can still read as
zero.

## Compatibility

Today a routine value is a bare function pointer. Changing it to a pointer to a record means
rebuilding all compiled CLU objects and libcluck together. Cluck will add a version to ordinary
routine symbols and the runtime initialization symbol so incompatible callers, callees, and
runtimes fail to link. The native ABI in `include/clu/abi.h` stays unparameterized and unchanged.

## How Portable CLU implements type parameters

Portable CLU, or PCLU, uses the same single-body strategy. For the [`max` example](#example), a
caller compiled against `max.spc` caches separate instances for `max[int]` and `max[string]`.
Both call the same C function.

### From the interface to the call

When compiling the caller, PCLU checks `max`'s `where` restrictions at compile time in
[`c_requires`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/cmpclu/coper.clu#L202-L210)
and
[`c_restrictions`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/cmpclu/coper.clu#L248-L275)
by substituting actuals into each required operation signature. That check rejects `max[bool]`
without seeing the body. Compiling the implementation separately emits one C function,
`max(CLUREF a, CLUREF b, CLUREF *ret_1)`, whose arguments use the word-sized
[`CLUREF`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/include/pclu_sys.h#L302-L316)
union. Alongside `max`, the module exports a
[`REQS`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/include/pclu_sys.h#L475-L482)
table listing only the required operation name `"lt"` and an
[`OWN_req`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/include/pclu_sys.h#L225-L230)
descriptor giving the size of each instance's `own` block.

On first entry, the caller saves `int_ops` and `max_of_t_reqs` in static arrays through
[`add_parm_info_type`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/new_parm_util.c#L74-L90)
and calls
[`find_prociter_instance`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/new_parm_util.c#L254-L307).
The runtime searches a
[fixed-size table](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/new_parm_util.c#L58-L59)
in
[`find_ops`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/new_parm_util.c#L563-L630)
for the same routine and parameters. It matches constants by word value and types by
`ops->type_owns`. On a miss,
[`build_parm_table2`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/new_parm_util.c#L362-L418)
scans `int_ops` by name and builds a small table with `lt` and a debugger entry. The new
instance's `op_owns` block points to this table. `find_prociter_instance` then records the
instance in the global table, and the caller caches its
[`OPS`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/include/pclu_sys.h#L484-L496)
handle in `max_of_int_ops`.

The direct call to `max[int]` passes its instance through two globals in
[`pclu_sys.h`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/include/pclu_sys.h#L361-L362).
The caller writes `max_of_int_ops->op_owns` and `max` into `generic_CLU_proc`, points
`CUR_PROC_VAR.proc` at it, and calls `max(CLU_7, CLU_42, &T_1_1)`. Inside `max`, the body casts
`CUR_PROC_VAR.proc->op_owns` to `max_OWN_DEFN *`, loads `t_ops->lt.fcn`, sets `CUR_PROC_VAR.proc`
to that routine, and calls it indirectly. Later calls reuse the table without searching by name.

Cluck passes the instance explicitly as `%inst`. The compiler assigns each required operation a
slot, and the caller supplies the matching routine directly. That drops both the global dispatch
state and the runtime search by name.

### Sharing and constructing instances

PCLU splits `own` storage across two pointers on every
[`CLU_proc`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/include/pclu_sys.h#L240-L247)
and `OPS` record, named `type_owns` and `op_owns`.
[`find_type_instance`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/new_parm_util.c#L119-L171)
allocates one `type_owns` block per cluster instantiation for cluster `own` variables and cluster
parameters. For a parameterized cluster operation,
[`find_typeop_instance`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/new_parm_util.c#L183-L245)
allocates a separate `op_owns` block for the routine's `own` variables and parameters and pairs
it with the cluster's shared `type_owns`.

Because `build_parm_table2` copies `ops->type_owns` into each smaller table, forwarding a type
preserves its identity. Suppose one routine requires `t has lt` and another requires `t has equal`.
When both forward `t = int` to an unconstrained `stamp[t]`, they reach the same `stamp[int]`
instance and share its `own` variables. Cluck uses canonical type descriptors for the same reason.

Take `depth[t](n)`, which calls `depth[array[t]](n - 1)` only when `n > 0`. On first entry to
each instance, PCLU calls `find_type_instance` and `find_prociter_instance` and caches the
handles in `op_owns`. That prepares the next instance without calling it, even when `n = 0`.
Cluck waits until execution reaches the call, so it skips that extra instance at the base case.

### Routine identity

PCLU can share the correct `own` block and still compare two procedure values incorrectly.

```clu
next = proc [n: int] () returns (int)
    own count: int := 0
    count := count + 1
    return (n * 10 + count)
end next
```

With `p = proctype () returns (int)`, evaluating `a: p := next[1]`, `b: p := next[2]`, and
`c: p := next[1]` allocates a fresh `CLU_proc` wrapper each time through
[`proctypeOPnew`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/proctype.c#L16-L34).
Even so, `a` and `c` still share `next[1]`'s `op_owns`, so calling `a()`, `b()`, and `c()`
returns `11`, `21`, and `12`. In
[`proctype.c`](https://github.com/nbuwe/pclu/blob/1a8ad7603ea20b9744942182a52810441182f6a6/code/sysasm/Opt/proctype.c#L37-L58),
`proctypeOPequal` compares only the C function pointer `x1.proc->proc == x2.proc->proc`, and
`proctypeOPsimilar` compares only the wrapper address `x1.proc == x2.proc`. As a result, PCLU
reports `a = b` as true for the distinct instances `next[1]` and `next[2]`, and reports
`p$similar(a, c)` as false for two evaluations of `next[1]`. Appendix II.13 specifies that both
`equal` and `similar` return true if and only if both arguments denote the same implementation of
the same abstraction with the same parameters. Cluck canonicalizes `{entry, inst}` records so one
pointer comparison handles both operations.

## Alternatives considered

### C++ and template instantiation

[Liskov et al. (1977)](https://doi.org/10.1145/359763.359789) described CLU's parameterized
abstractions two years before Bjarne Stroustrup began work on
[C with Classes](https://www.stroustrup.com/hopl2.pdf#page=4). Stroustrup cited
[CLU's support for parameterized types](https://www.stroustrup.com/hopl2.pdf#page=31) when
describing a gap in early C++. He first presented
[C++ templates in 1988](https://www.stroustrup.com/hopl2.pdf#page=43).

C++ checks dependent operations such as `a < b` in `max<T>` during
[instantiation](https://eel.is/c++draft/temp.res.general). C++20
[concepts](https://eel.is/c++draft/temp.constr.general) constrain the template arguments. A
concept requiring only `<` still lets the body use `>` when the actual type supports it. Cluck
checks the body of `max` once against its `where` clause, even when nothing calls it, and rejects
`a > b` unless that clause declares `t$gt`.

In a C++ version of the [`next` example](#routine-identity), a local `static` variable gives
[each specialization its own counter](https://eel.is/c++draft/temp.fct.spec.general#2), much like
CLU's `own`. Calls to `next<1>()`, `next<2>()`, and `next<1>()` return `11`, `21`, and `12` even
across separately compiled files.

For a library, the difference is who gets to choose new parameters. A C++ caller can implicitly
instantiate `next<3>` when the
[template definition is reachable](https://eel.is/c++draft/temp.pre). A library can keep the body
private and supply [explicit instantiations](https://eel.is/c++draft/temp.explicit), but if it
supplies only `next<1>` and `next<2>`, a call to `next<3>` fails to link. Cluck has to let a
caller choose `next[3]` with only `next.spc` and link against the existing object file.

### Rust and ahead-of-time monomorphization

`rustc` compiles a specialized copy of a generic body for each concrete instantiation. Rust calls
this [monomorphization](https://rustc-dev-guide.rust-lang.org/backend/monomorph.html).
The compiler can call required operations directly, inline them, and use type-specific layouts
without going through `%inst`. Rust still compiles crates separately by
storing generic bodies in
[crate metadata](https://rustc-dev-guide.rust-lang.org/backend/libs-and-metadata.html) so
downstream crates can instantiate the copies they need.

Cluck can compile a call to `max[int]` with only `max.spc`, which has no body to specialize.
Embedding checked bodies in object files would let cluck specialize at link time, at the cost of
an extra code generation pass over objects and archives before running the host linker. Even then,
tracing every call from `f[t](n)` to `f[array[t]](n - 1)` would generate infinitely many
specializations. On the equivalent Rust example using `Vec<T>`, `rustc` hits its recursion limit
during instantiation. The shared body handles `f[int](2)` in three calls.

### Java and type erasure

Under
[JLS §4.6](https://docs.oracle.com/javase/specs/jls/se21/html/jls-4.html#jls-4.6), Java compiles
each generic declaration to one shared bytecode body. It erases each type variable to the erasure
of its leftmost bound, or `Object` when unbounded, and strips type arguments from parameterized
types. Erasure keeps separate compilation against class interfaces working, avoids code growth,
and needs no runtime instance table.

CLU needs runtime parameter data that erasure drops. `where` clauses constrain arbitrary types
structurally, including primitive types like `int` and `bool`, and `max[int]` has to dispatch to
`int$lt`. Even `stamp[t]()`, which takes no arguments that could identify `t`, needs separate
`own` blocks for `stamp[int]` and `stamp[char]`. Creating an `array[t]` also requires the element
width. Passing that information explicitly brings us back to an instance.

### Go and shape sharing with dictionaries

The
[Go 1.18 compiler](https://go.googlesource.com/proposal/+/master/design/generics-implementation-dictionaries-go1.18.md)
shares one body for each combination of type shapes. Pointer types share a shape, and so do types
with the same underlying type. The caller passes a dictionary for the concrete type arguments,
with type descriptors and references to dictionaries for nested calls. For a method call on a
type parameter, an `itab` interface table from the dictionary lets the shared body dispatch
through the constraint interface. That limits code growth compared with full monomorphization
while keeping layout-specific machine code per shape.

Because Go 1.18 builds dictionaries at compile time, it rejects recursion that nests a type deeper
at each step. Even a single shared body would need infinitely many dictionaries for the possible
types. Cluck builds instances on demand instead. Separate bodies for byte and word storage could
drop width checks like the one on `max`'s result store. Because every generic argument is already
passed as an `i64`, cluck keeps one body and accepts that cost.

### Swift as a close analogue

Swift takes a similar approach to cluck. An unspecialized generic function accepts runtime
[type metadata](https://github.com/swiftlang/swift/blob/main/docs/ABI/TypeMetadata.rst) and
protocol witness tables, specified in Swift's
[generic signatures](https://github.com/swiftlang/swift/blob/main/docs/ABI/GenericSignature.md)
ABI. Swift can pass values of unknown layout
[by address](https://github.com/swiftlang/swift/blob/main/docs/ABI/CallingConvention.rst) and use
[value witnesses](https://developer.apple.com/videos/play/wwdc2016/416/) to copy and destroy them.
In cluck, each argument fits in one word and the garbage collector manages object lifetimes.
Cluck's `%inst` also ties each routine's `own` storage to its type and constant arguments.

Swift can [specialize a shared body](https://developer.apple.com/videos/play/wwdc2024/10217/) when
the implementation and concrete types are visible. A future cluck specialization of `max[int]`
could call `int$lt` directly and still use the same instance for routine identity.
