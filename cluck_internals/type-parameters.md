# Type parameters

This is the design for parameterized procedures, iterators, and clusters in cluck (§13.4).
Section numbers refer to the [CLU reference manual](../clu_docs/clu_reference_manual.pdf).

## One shared body

Cluck will compile one shared body for each parameterized procedure, iterator, or cluster operation.
An extra argument, `%inst`, points to the type descriptors, constant values, required operations,
and `own` storage for one choice of parameters.

Shared code preserves separate compilation (§4). A caller can compile against a `.spc` interface
before the implementation exists. The ordinary host linker can still link objects and archives.
Compiling a separate copy for each set of parameters would allow direct calls to type operations,
but would require access to the body or another code generation step at link time.

Consider a procedure `f[t](n)` that calls `f[array[t]](n - 1)` only when `n > 0`. CLU permits
arbitrary recursion (§3.2). Starting at `f[int](2)`, execution stops after three calls. A compiler
following every possible call ahead of time keeps adding another `array` forever.

Cluck checks the substitution in §13.4 statically. Sharing code costs a lookup on first use
and an indirect call per required operation. Each distinct instance lives until program exit.

## Example

Consider `max` and a call `max[int](7, 42)` from another module.

```clu
max = proc [t: type] (a, b: t) returns (t)
    where t has lt: proctype (t, t) returns (bool)
    if a < b then return (b) else return (a) end
end max
```

Cluck desugars `a < b` to `t$lt(a, b)` and emits one generic entry for `max`. That entry loads
the routine in slot 0 of `%inst`'s operation table and calls it indirectly.

When compiling the caller against `max.spc`, cluck verifies that `int$lt` has type
`proctype (int, int) returns (bool)`. It rejects `max[bool]` here because `bool` has no `lt`.

On first use the caller asks libcluck for the instance of `max[int]` with `int`'s type descriptor
and `int$lt`. It passes the instance and the words `7` and `42` to the shared body. The comparison
returns true, so `max` writes `42` into slot 0 of the caller's outcome buffer and returns status 0.

## Static checking and `where` clauses

Parameters may be `type` or compile-time constants of `int`, `real`, `bool`, `char`, `string`, or
`null` (§13.4). Cluck checks the number, order, and types of the actuals and substitutes them into
the signature. For a formal `n: int`, the body reads `n` from `%inst` and can forward it as `p[n]`.
Section 8.3.2 forbids invoking an operation on a formal in a constant expression, ruling out
`p[n + 1]`. Ordinary run-time addition is fine.

Cluck checks each body once, even if unused. A type parameter exposes only operations declared
by `where`, directly with `has` or through a type set with `in`. Cluster routines may declare
their own parameters and add restrictions. Cluck checks the extra requirement for `t$similar`
when selecting `set[t]$similar`. Routine signatures must match exactly. Only the order of signal
names is immaterial (§7.14).

A restriction naming a parameterized operation must supply its parameters (§13.4). These
`op_name` constants may use a non-type formal like `n`, but may contain neither a type parameter
nor the type variable bound by a type set. A data abstraction cannot restrict itself directly or
indirectly through `op_name` constants.

## Calling conventions and routine values

Direct calls to ordinary compiled routines, `libcluck`, and native routines keep today's typed
signatures ([exceptions](exceptions.md), [iterators](iterators.md), [native ABI](native-abi.md)).
Generic entries and calls through CLU routine values, including `where` operations, pass one
`i64` per argument. Here are two-argument examples.

```llvm
declare i32 @generic_proc(ptr %out, ptr %inst, i64 %a, i64 %b)
declare i32 @generic_iter(ptr %out, ptr %body, ptr %env, ptr %inst, i64 %a, i64 %b)
```

Generic and indirect calls convert arguments using `encode_word` and `decode_word`
(`src/codegen/builtin.rs`). A generic iterator's `%inst` stays separate from the caller's
`%body` and `%env`. The loop body keeps its `(ptr %env, ptr %values)` signature. A loop inside a
generic routine captures that enclosing routine's `%inst` in `%env` (`src/codegen/for_loop.rs`).

Each routine value (`proctype` or `itertype`) becomes a pointer to a canonical `{entry, inst}`
record. An ordinary target pairs a small adapter with `inst = null`. A generic target pairs
its shared entry with its instance.

Consider `apply[real](f, x)` where the body calls `f(x)`. It loads `entry` and `inst` from `f` and
calls through `entry` with that instance and the bits of `x`. If `f` is an ordinary procedure,
its adapter reinterprets the word as a `double` before making the typed call. If `f` is `id[real]`,
its shared body takes the word directly.

Routine identity (`=`, Appendix II.13) stays one pointer comparison across files. Ordinary CLU
routines export a static record from their defining object. Unparameterized built-ins and native
routines used as values share one `linkonce_odr` record per routine. Addresses matter, so these
records must never have `unnamed_addr`. For parameterized routines and operations of constructed
types, libcluck returns the same record whether code names an operation directly, as in
`array[int]$fetch`, or obtains it through `array[t]$fetch` with `t = int`.

## Type descriptors and operation tables

Results, yields, signals, and fields keep their 8-byte `clu_slot` layout. A `bool`, `null`, or
`char` defines only the first byte. Generic code uses the type descriptor to load one byte
(zero-extended to `i64`) or eight bytes and to store the matching width. Cluster values, including
`cvt` results even when `rep = bool`, and `oneof` and `variant` payloads always use a full word.

Descriptors also give the element size for `array[t]` and `sequence[t]` and say when storage may
contain pointers. Cluster words always require scanning. Libcluck uses `GC_MALLOC` for scanned
storage and `GC_MALLOC_ATOMIC` for pointer-free storage.

Both `.spc` and the defining module expand type sets, reject conflicting signatures for the same
operation, and remove duplicates. A routine reuses inherited cluster slots. Order slots by formal
position (cluster parameters first), ASCII operation name, and canonical `op_name` constants,
using positions for forwarded formals. The body loads each routine pointer by fixed index.

Callers fill `where` slots when creating an instance. They supply concrete operations, forward
slots from an enclosing `%inst`, or derive operations for constructed types using the component
operations. This requires extending built-in lookup to handle cluster components and implementing
missing collection operations such as `array[t]$copy`.

Cluck checks operations inside a body statically but builds their instances on first use.
In Figure 7 of §13.4, `list[t]$similar` calls `rep$similar`, which in turn needs
`list[t]$similar` for the tail. By then the first instance exists and can be reused. Eagerly
building both tables would loop.

Each parameterized cluster exports a function that finds or creates its instance, keeping `rep`
and its `own` layout private. For `set[array[t]]` the caller supplies the descriptor for `array[t]`
and its `equal` operation. Additional restrictions belong to the selected operation's instance.

## Symbols, interning, and `own` storage

Each generic symbol includes a fingerprint of the public interface. Examples with sample hashes
are `CLU_gproc_max$a1b2c3d4e5f60718`, `CLU_gtype_set$9f8e7d6c5b4a3210` for the cluster
instance function, and `CLU_giter_set$elements$0123456789abcdef`. Actual parameters stay out of
the symbol, so `max[int]` and `max[real]` reference the same entry.

The fingerprint covers the internal ABI version, parameter kinds and positions, the enclosing
cluster's parameters and restrictions, the public signature, and the ordered operation slots with
their signatures. Sort signals by name. Identify cluster types in signatures by name and actuals.
Instantiating a cluster references its own fingerprinted symbol. Adding an unrelated operation
to a cluster therefore leaves the symbols of routines that merely accept its values unchanged.

Semantic analysis and libcluck use the same canonical keys. Scalar actuals carry a type tag.
Reals compare by IEEE 754 bits after normalizing `-0.0` to `0.0` (Appendix II.4). Strings compare
by byte length and content. Structural types expand aliases and sort fields and signals.

Libcluck supplies static descriptors for primitive types. Each module using an unparameterized
cluster or foreign type emits a `linkonce_odr` descriptor keyed by its declared type identity.
The native descriptor's display name is only for diagnostics.

Libcluck interns descriptors and instances on demand. A rooted, GC-scanned table returns the same
pointer for the same definition, ordered typed actuals, and enclosing cluster instance. Each use
site caches successful lookups in a module-private global for concrete parameters or on the
enclosing instance for lookups that depend on its parameters.

Own variables follow §13.5. For example, `c[int]$q[1]` and `c[int]$q[2]` share the cluster's
`own` block and initialization flag. Each routine instance has a separate flag and pointer to
its own block. On first call the routine ensures both GC-scanned blocks exist, even for variables
without initializers. If either allocation fails, the call signals `failure("out of memory")` and
leaves the routine flag clear for retry. Once storage exists the routine claims its flag and runs
cluster initializers before routine initializers (`src/codegen/routine.rs`). Taking a routine's
address runs no initializers.

Locals of type `t` and `own` variables need an initialized bit wherever the compiler cannot
establish assignment. An unset read signals `failure("uninitialized variable")` (§§8.2.1, 13.5)
before the value can be used, including as a routine pointer. Today an unset `own` integer can
still read as zero.

## Compatibility

Today a routine value is a bare function pointer. Changing it to a pointer to a record requires
rebuilding all compiled CLU objects and libcluck together. Version ordinary compiled routine
symbols and the runtime initialization symbol so incompatible callers, callees, and runtimes
fail to link. The native ABI in `include/clu/abi.h` remains unparameterized and unchanged.
