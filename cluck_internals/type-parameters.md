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

### Resolving names and restrictions

The parser keeps the arguments and source spans of a bracketed name. The library registers
module names, parameter lists and exported operation names before resolving signatures. The
binding of the name decides what `a[i]` means. A generator takes constant actuals and a value
uses `fetch`. Resolve ambiguous actuals such as an equated name against the expected
parameter kind. Reject a missing actual, a kind mismatch or an extra argument at the use.
An uninstantiated generator cannot serve as a routine value or as `start_up`.

Semantic analysis gives each formal a distinct identity. Inside a body, `t` equals only itself
and its aliases. Likewise `buf[n]` and `buf[m]` differ when `n` and `m` are distinct formals.
At a call site substitute the actuals before checking arguments, results and handlers.
A [handler for a signal carrying `t`](exceptions.md#signals-across-parameterized-calls)
illustrates why these checks happen in different scopes.

A type set has its own scope and its own kind of equate. In `{s | s has ...}` both names must
match. Resolve its local equates and free names at the definition. Only the bound `s` changes
when expanding `u in ...`. In Figure 7 of §13.4 the `t` in `sim_type` still denotes the cluster
parameter. Section 8.1 treats type sets separately, so cluck gives the binder a fresh identity
even if its spelling matches an outer name. Reject duplicate local definitions and use of a
type set as a value or type.

Check every routine that a type set's equates select at the definition, even if nothing uses the
set. The binder has only its own set's `has` operations, and the same holds for the binder of an
enclosing set. This covers `s$lt`, a built-in like `array[s]$copy` that needs `s$copy`, a generic
routine like `need[s]` and a cluster operation like `bag[s]$srt`. A `where` clause that uses the set
cannot supply a missing operation. Check a cluster type that mentions the binder, such as `bag[s]`
in `pack: proctype (s) returns (bag[s])`, where `u in ...` expands the set, with the whole `where`
clause in scope. Thus `u in {s | s has pack: ...}, u has lt: ...` is legal even if `bag` requires
`lt` and the set omits it.

Use one operation resolver for `has`, expanded `in` restrictions, built-in requirements and
sugared calls such as `x[i]`. For a formal, look only in its declared requirements. For a
cluster, select an exported operation, supply its actuals, check its own restrictions and
compare its public signature after substitution. A hidden `equal`, an unsupplied `equal[n]`
or an `equal` that signals `overflow` cannot satisfy a requirement for a plain comparison.
Report the chain of failed requirements at the selection, down to the missing operation or
mismatched signature. Desugaring retains that resolution so code generation never repeats it.

Checking a signature can lead back to the same requirement. For example, `set[t]` might
require `t$to_set` to return `set[t]`. Checking `d$to_set` against that signature brings
the checker back to `set[d]`. Track each obligation by declaration, substituted actuals and
requirements in scope. Treat a repeated active obligation as a back reference. Accept the
group only once every operation exists and every signature and remaining restriction matches.
This rule applies to recursive type references. Cyclic equates and the forbidden dependencies
through `op_name` constants still fail.

### Equates and constant arguments

A signature such as `read = proc (x: buf[limit])` needs the value of `limit` before the
library can compare declarations. Resolve signatures and equates on demand with a shared
dependency stack. Follow references in every actual, including the `n` in `c$q[n]`. A forward
reference is legal. Re-entering an unfinished definition through a value dependency is a
cycle (§8.3). Report that path. Referring to a cluster by its registered name needs no
expansion of its `rep`, so `list[t]` can still contain a `list[t]`. Check the remaining
equates even in unused bodies and specifications. An evaluated `1 / 0` is a compile-time error.

The constant evaluator keeps the identity of a formal through aliases. Within a generic body,
`m = n`, `less = t$lt` and `check = force[t]` can all be equates. A routine constant records
its definition and symbolic actuals or its required operation slot. At a use, load the formal
or operation from the instance, or obtain the canonical routine record. A failed allocation
there raises `failure` at that use. Merely declaring the equate runs no code.

Cluck reads the operand rule in §8.3.2 to include values that depend on a formal. Check this
before folding, including constructor elements and skipped `cand` or `cor` operands. Thus
`m + 1` with `m = n` and a constant comparison of `f[t]` with `f[int]` are illegal. The latter
could change truth value across instances. A formal in the owner type alone need not prevent
folding. For example, a `oneof` constructor like `rep$make_empty(nil)` in the list example can
retain its symbolic result type and constant payload. For `empty = sequence[t]$new()`, the
compiler folds the empty sequence and keeps its symbolic element type. Each use constructs
the value with the element width from `t`'s descriptor, following the
[constant materialization rules](implementation-limits.md#constant-values-in-equates).
Only built-in constant operations can run during folding. A call through a required operation
runs only in executable code.

## Calling conventions and routine values

Direct calls to ordinary compiled routines, unparameterized libcluck operations, and
unparameterized native routines keep today's typed signatures, as described in
[exceptions](exceptions.md), [iterators](iterators.md), and [native ABI](native-abi.md). Generic
entries and calls through CLU routine values, including `where` operations, pass one `i64` per
argument. Two-argument generic signatures look like this.

```llvm
declare i32 @generic_proc(ptr %out, ptr %inst, i64 %a, i64 %b)
declare i32 @generic_iter(ptr %out, ptr %body, ptr %env, ptr %inst, i64 %a, i64 %b)
```

Evaluate the routine primary once, including its instance lookup, then evaluate arguments
left to right (§9.3). A failed lookup skips the arguments. Skipping the call in a short-circuit
expression skips the lookup too.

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
For an ordinary native routine with a [generated binding](native-abi.md#building-the-binding),
the binding object exports the record. Ordinary native routines without a binding and
unparameterized built-ins share one `linkonce_odr` record per routine. Addresses identify
routines, so these records must never have `unnamed_addr`. For parameterized routines and
operations of constructed types, libcluck returns the same record
whether code names `array[int]$fetch` directly or gets it through `array[t]$fetch` with
`t = int`.

## Type descriptors and operation tables

Results, yields, signals, and fields keep their 8-byte `clu_slot` layout. A `bool`, `null`, or
`char` defines only the first byte. Generic code checks the type descriptor to load either one
byte zero-extended to `i64` or eight bytes, and stores the matching width. Cluster values always
use a full word, including `cvt` results even when `rep = bool`. Payloads of `oneof` and
`variant` always use a full word as well.

Type descriptors also give the element size for `array[t]` and `sequence[t]` and tell libcluck
whether storage can hold pointers. Cluster words always require GC scanning. Libcluck uses
`GC_MALLOC` for scanned storage and `GC_MALLOC_ATOMIC` for pointer-free storage. Arrays keep
the current rule that all eight-byte element storage is scanned, even for `int`.

When compiling either a `.spc` file or the defining module, cluck expands type sets, rejects
conflicting signatures for the same operation, and drops duplicates. A cluster routine reuses
the slots it inherits from its cluster. Cluck orders slots by formal position with cluster
parameters first, then by ASCII operation name, and then by canonical `op_name` constants.
It identifies forwarded formals by position. The body loads each routine pointer by a fixed index.

Callers fill `where` slots when creating an instance. A caller supplies concrete operations,
forwards slots from an enclosing `%inst`, or derives operations for constructed types from their
component operations. Slot numbers stay fixed after substitution. If `op[n]` and `op[1]`
coincide when `n = 1`, check both requirements and fill both positions with the same record.

Cluck checks operations inside a body at compile time, but builds their instances on first use.
In Figure 7 of §13.4, `list[t]$similar` calls `rep$similar`, which in turn needs
`list[t]$similar` for the tail. By that point the first instance already exists and libcluck
reuses it. Building both operation tables up front would loop forever.

Each parameterized cluster exports a function that finds or creates its instance, which keeps
`rep` and the cluster's `own` layout private. For `set[array[t]]`, the caller supplies the type
descriptor for `array[t]` and its `equal` operation. Additional restrictions declared on a
cluster operation belong to that operation's instance.

## Operations on constructed types

Take `record[a: t]$copy`. The compiler knows the selector and the signature. Only the instance
knows which routine copies `a`. For a shared call, libcluck provides a word entry for each
operation of the built-in type family. Its instance supplies the owner descriptor, selector
index if needed and required component routine records in field or tag order. The entry reads
each component at its declared width and calls its routine with that routine's own instance.
Concrete direct calls can still use the helpers in `src/codegen/record_ops.rs`. Every routine
value uses the canonical entry, even when all field types are known.

The requirements come from Appendix II.7 through II.12. Check them for every component, including
inactive tags and elements of empty collections.

| Owner | Operations independent of component operations | Operations requiring component routines |
| --- | --- | --- |
| `array`, `record`, `variant` | `equal` compares identity. `copy1` makes a shallow copy. | `similar1` calls `equal`. `similar` and `copy` call their namesakes. |
| `sequence`, `struct`, `oneof` | Access and construction need no comparison or copy. | `equal`, `similar` and `copy` call their namesakes. |

Both `fill_copy` operations check for a negative size before calling the element's `copy` once
per position on the original argument. Compare lengths and, for arrays, low bounds first.
Visit indices in increasing order and fields in lexicographic order. Stop at the first false
comparison or failure. For tagged values, unequal tags compare false. Only the active payload
needs a call. Save the tag before calling out. A record copy starts with a shallow copy, just
like [array copy](#tracing-arraytcopy-in-libcluck).

An array comparison uses the original index range and fetches each pair from the live arrays.
A callback can change the next element or move the storage. Recheck bounds and reload the
storage on every iteration. If an index disappears, the implicit handler turns the unhandled
`bounds` into `failure("unhandled exception: bounds")`, as in the loop in Appendix II.7.

### Image streams

Appendix III.6 gives the signatures for reading and writing a type `t` on an image stream.

```clu
encode: proctype (t, istream) signals (not_possible(string))
decode: proctype (istream) returns (t) signals (end_of_file, not_possible(string))
```

A generic body declares the operation it uses in its `where` clause. For a collection,
derive each operation separately from the corresponding component operations. For example,
`array[t]$decode` requires only `t$decode`. The shared entry calls that record with its
own instance and reads the result at `t`'s width. Propagate failures and declared signals by
name. In particular, `not_possible` is status 2 for `encode` and 3 for `decode`.

Clusters opt in through exported operations. Cluck takes the explicit rule that `any` has
no operations in Appendix II.14 to override the general wording in Appendix III.6. A missing
component operation therefore prevents selection, just as for `copy`. Procedure and iterator
types supply both operations but signal `not_possible`. Instance pointers, code addresses
and descriptor addresses never go on the stream.

## Type inclusion and `any`

Every CLU object has one base type and also belongs to `any` (§7.7). Consider two ways a
generic procedure can receive the same integer.

```clu
box_it = proc [t: type] (v: t) returns (any)
    return (v)
end box_it

get_force = proc [t: type] () returns (proctype (any) returns (t) signals (wrong_type))
    return (force[t])
end get_force
```

The call `a: any := box_it[int](7)` allocates a box holding the descriptor for `int`
and the word 7. The call `b: any := box_it[any](a)` passes the same box through. If the
second call wrapped the first box in another one, `force[int](b)` would lose the original
type and fail.

### Representation

An initialized `any` occupies one slot. It holds a non-null pointer to an immutable box.
Only libcluck sees the layout. [Native C](native-abi.md#what-the-c-function-receives) sees
an opaque `const clu_any *` for a declared `any` argument.

```c
typedef struct clu_any {
    const clu_type *type;  /* canonical descriptor of the object's base type */
    uint64_t value;        /* full-word encoding of the object */
} clu_any;
```

Libcluck allocates the box with `GC_MALLOC` because the word can hold a pointer. Arrays and
sequences of `any` store scanned eight-byte pointers. The box holds the base type's full word,
with a byte zero-extended. Boxing an array preserves its identity. Updating an element through
the array recovered by `force[array[int]]` changes the original.

When the source already has static type `any`, pass the pointer through. Otherwise call
`CLU_RT_box_any(out, source_descriptor, word)`. For a formal `t`, only the descriptor can tell
the shared body whether the word is already a box. If so, the helper returns that pointer.
Otherwise it allocates one box. Both paths store the pointer in `out[0].p` and return
`CLU_NORMAL`. Types such as `array[any]` and `cell[any]` are base types and get their own
descriptors.

### Where a conversion is legal

Keep two checks in semantic analysis. Inclusion from `S` to `T` means `S = T` or `T = any`
(§9.1). This rule applies only to the outer type. An `array[int]` cannot be assigned to an
`array[any]`, where another caller could store a string. Routine signatures likewise require
an exact match.

| Check | Where it applies |
| --- | --- |
| Inclusion | Assignment, local and `own` initialization, arguments, constructor elements and fields, updates, loop variables, `return`, `yield` and `signal` |
| Exact equality | `when` payloads, `resignal`, `exit`, `tagcase` bindings, routine types and required operations |

A declaration of `signals (bad(any))` allows `signal bad(3)`. A handler declaring
`when bad (x: any)` cannot catch `bad(int)`. A routine that wants to forward `bad(int)` as
`bad(any)` must catch the integer and signal again. Landing blocks never need to allocate
a box.

`any` has no operations (Appendix II.14). Cluck accepts `array[any]$new()` and rejects
`array[any]$copy`, `sequence[any]$equal` and `max[any]`. A type equate can name `any`, but
a constant parameter cannot have type `any` (§13.4).

Sequence and oneof types are constant types whatever their components (§8.3.2), so
`s = sequence[any]$[3]` is a legal equate, and so is `x = s[1]`. The evaluator keeps the 3 as an
`int` inside an `any` constant, and each use makes the box at run time. A call of `force[int]`
isn't an operation of a constant type, so it can't appear in a constant expression.

### Allocation failure and evaluation order

Each conversion that can allocate is a raise site for `failure(string)`. Reserve one scratch
slot. If allocation fails, the helper puts the prebuilt `"out of memory"` message there and
returns `CLU_FAILURE`. Dispatch it to the handler for the conversion site.

- For assignments, calls, `return`, `signal` and `yield`, evaluate the expressions left to
  right, then convert left to right. Only then store the targets, enter the callee or publish
  the slots. A later argument that signals takes precedence over boxing an earlier one.
  `up` only changes a value's type, so a conversion under it waits too. With `rep = any`, that
  covers a `cvt` result as well as a written `up(3)`, including one that then becomes an `any`.
  For multiple results, load all live slots before a boxing call reuses the scratch buffer.
- Array and sequence constructors evaluate and convert one element at a time. A nonempty
  array with an explicit low bound starts with a one-element fill. Other arrays start with
  `create` and sequences start with `new`. Append the remaining elements in order. A failed
  call or conversion skips the remaining elements. Record and structure constructors evaluate
  once per field name in source order, even for grouped fields (§10.6). Convert the results
  before storing them in canonical field order.
- Boxing for a declared `yield` happens in the iterator before it calls the body. Boxing for
  a [loop variable](iterators.md#inside-the-body-function) happens in the body function
  before any loop variable changes. If that conversion fails, save the transfer to the
  enclosing handler and return `CLU_STOP`. The iterator returns normally and the caller
  completes the transfer.

### Recovering the value with `force[t]`

`force[t]` has type `proctype (any) returns (t) signals (wrong_type)` for every `t` (§10.11).
A direct call obtains the target descriptor while evaluating the primary, evaluates the
argument, converts it to `any` if needed and calls `CLU_RT_force(out, target, word)`. The word is
the box pointer, as in a call through a routine value, so both calls have the same LLVM type.
Descriptor lookup and argument conversion can fail. The type test itself never allocates.

1. For `force[any]`, return the original box in `out[0].p` with status 0. Thus
   `force[int](force[any](b))` returns 7 in the opening example.
2. Otherwise compare `box->type` with `target` by pointer equality. On a match, write
   `box->value` at the target's slot width and return 0. A `char` uses one byte. A cluster
   represented by `char` uses eight.
3. On a mismatch return status 2 for `wrong_type` without writing a payload. For instance,
   `force[array[any]]` fails on a boxed `array[int]`.

As a routine value, `force[t]` uses a canonical record keyed by the generator and target
descriptor. The shared entry `CLU_RT_force_entry(out, inst, word)` gets the target from
`inst` and calls the same helper. Thus `force[int] = get_force[int]()` across files.
An equate can name that procedure. Obtaining its record on first use can raise `failure`.

## Cluster boundaries with `up`, `down` and `cvt`

The following cluster uses its type parameter as its representation. For `cell[char]`,
`make` writes eight bytes and `get` writes one. Both return the same character bits.

```clu
cell = cluster [t: type] is make, get, items, fail_rep, fail_abs
    rep = t

    make = proc (x: t) returns (cvt)
        return (x)
    end make

    get = proc (c: cvt) returns (t)
        return (c)
    end get

    items = iter (c: cvt) yields (cvt)
        yield (c)
    end items

    fail_rep = proc (f: proctype () signals (bad(t))) signals (bad(cvt))
        f() resignal bad
    end fail_rep

    fail_abs = proc (f: proctype () signals (bad(t))) signals (bad(cvt))
        fail_rep(f)
            except when bad (c: cell[t]):
                signal bad(down(c))
            end
    end fail_abs
end cell
```

Only cluster routines can use `up` and `down` (§10.10). This includes hidden routines and
excludes cluster `own` initializers. Allow `cvt` only at the top level of an argument, result,
yield or signal type in a cluster routine (§13.3). Reject `array[cvt]`, `force[cvt]` and
`cvt` in local declarations and restrictions.

The compiler keeps a `cvt` flag per position. The public signature replaces each `cvt` with
`cell[t]`. This signature governs even recursive calls inside the cluster, as well as routine
values, `where` checks and interface fingerprints. The body sees `rep` at each flagged position.

- On entry, `down` decodes the cluster word to the representation type. For `rep = t` the
  value is already a word. For a concrete `rep = char`, decode it to a byte.
- On return, yield or signal, `up` encodes the representation as a full cluster word.
  With `rep = t` a byte value has already been zero-extended. Even when `t = char`,
  `items` must write all eight bytes. A loop variable of type `any` receives a box tagged
  with `cell[char]`, so `force[char]` fails on it.
- Cluck checks the operand of `up` by the same inclusion rule as a `cvt` result. With
  `rep = any`, both `up(3)` and `return (3)` under `returns (cvt)` first box the integer.
  The abstract cluster word now contains that pointer. Converting the cluster to `any`
  needs an outer box with the cluster descriptor. The two boxes represent different types.

In `fail_rep`, the implicit handler for `resignal bad` expects the inside type `t` (§12.3).
For `cell[char]`, it loads one byte from the callback's scratch slot, zero-extends it and
writes the full word into its caller's outcome buffer. Copying the entire scratch slot
would expose seven undefined bytes.

In `fail_abs`, the call to `fail_rep` raises `bad(cell[t])`. Writing `fail_rep(f) resignal bad`
would fail the exact type check. The explicit handler binds the abstract value and uses
`down` to supply the representation required by the enclosing `signal`.

## Symbols, interning, and `own` storage

Ordinary compiled CLU procedures and iterators carry a fingerprint of their public
signature. For example, `CLU_v1_proc_answer$e90f8a0845e1bbf4` returns one `int` and takes
no arguments. The routine value record adds `.value` to the same symbol, including when a
generic routine needs it as a required operation. A stale caller then names a symbol the
implementation does not define, and the link fails (§4). Native `CLU_RT_*` names stay unchanged.

Constant folding or unreachable code can remove a routine's name from the generated instructions,
as in `same = answer = other`. Semantic analysis records every non-generic compiled CLU routine
the source names, including non-generic operations required by generic and built-in routines.
Each object lists the external ones in an internal constant table, `CLU_v1_references`, which
`llvm.used` protects from section garbage collection. Each entry costs one pointer and adds no
instructions. Parameterized routines themselves and unused specifications add no entries.

Each generic routine symbol starts with the internal ABI version and ends with a fingerprint
of the public interface. For example, `CLU_v1_generic_max$63a8014ceef3eec6` names the shared
procedure for `max[int]` and `max[real]`. The caller supplies the actual parameters at run time.

Each defining module also emits one strong, read-only symbol (`CLU_v1_def_<name>`) per
top-level procedure, iterator or cluster. This one-byte marker keeps the same name when the
interface changes. Linking two implementations of a cluster then fails with a duplicate
symbol error even if all their operation fingerprints differ.

The generic fingerprint covers parameter kinds and positions, the enclosing cluster's
parameters and restrictions, the public signature, and the ordered operation slots with
their signatures.
Cluck sorts signals by name and identifies cluster types in signatures by name and actuals.
For [native bindings](native-abi.md), include the binding kind, case-sensitive C name and ABI
version in the fingerprint as well.
A cluster descriptor uses the cluster name and parameter kinds. Adding an unrelated operation
leaves the symbols of routines that only accept its values unchanged.

Semantic analysis and libcluck use the same canonical keys. Scalar actuals carry a type tag.
Reals compare by IEEE 754 bits after normalizing `-0.0` to `0.0` (Appendix II.4), and strings
compare by byte length and content. Structural types expand aliases and sort fields and signals.
Build keys from the constructor, names and canonical child descriptors, with distinct tags for
argument, result, yield and signal lists. Compare complete keys on a hash collision. For public
fingerprints, hash each distinct node once using length-prefixed names and ordered child hashes.
Shared subtrees then cost space once, even in a chain of types that each mention the previous
type twice. Pointers and local binding names never enter a link symbol.

Libcluck supplies static descriptors for primitive types. Each module that uses an
unparameterized cluster or foreign type emits a `linkonce_odr` descriptor keyed by its declared
type identity. Never mark a type descriptor `unnamed_addr`. Merging two descriptors with
identical layouts would let `force[t]` accept a different nominal type. The native
descriptor's display name is only for diagnostics.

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

### Reading a variable before assignment

A word of zero can be a valid `int`, `bool` or cluster value. Cluck tracks assignment with a
separate bit for every possibly unset binding (§§8.2.1, 13.5). This rule also applies to
ordinary routines. A local starts clear each time execution reaches its declaration, before
its initializer. Parameters supplied by the caller start assigned. An `own` bit lives with its
value across calls. In particular, `max[int]` and `max[real]` share code but would have separate
values and bits for any routine `own`.

Check the bit before loading the value. A clear bit raises `failure("uninitialized variable")`
at the read, so an enclosing handler can catch it. A skipped operand never reads the bit.
Store the value before setting the bit. For a multiple assignment, finish all evaluations and
conversions before changing any target. If they fail, existing targets keep their old values
and newly declared targets stay unset. A [loop body](iterators.md#the-environment) captures
both addresses so that assignment survives a `break`. Code generation can omit checks and bits
where every path to the read has assigned the variable.

The start flag and the assignment bits answer different questions. If a cluster initializer
re-enters the same operation, both start flags are already set. The recursive call sees only
the assignments that have finished. If initialization signals, those values survive and a
later call skips the started initializers. A read of an unfinished variable still fails.
This differs from failure to allocate the block before initialization begins.

## Generic operations in libcluck and native C

The CLU expression `max[int](7, 42)` looks the same whether CLU or C implements the procedure.
The compiler reads the binding from the specification and passes the instance and two words.
The difference is how C gets `int$lt` and writes the result. The
[native ABI](native-abi.md#generic-native-routines) specifies the proposed interface.
The compiler and runtime don't implement it yet.

### Native interface declarations and code generation

A library declares the [earlier example](#example) in `demo.spc`. Put the C name after the
`where` clause and before `end`. The word `native` has this meaning only in a specification.

```clu
max = proc [t: type] (a, b: t) returns (t)
    where t has lt: proctype (t, t) returns (bool)
    native "demo_max"
end max
```

The proposed `cluck native demo.spc` command checks the interface and emits two files.

- `demo.h` includes `<clu/abi.h>`, declares accessors and callback helpers, and maps `demo_max`
  to a C symbol that includes the routine's interface fingerprint.
- `demo.o` defines those helpers and the shared CLU entry. The entry calls the C implementation
  and checks its status and the slots that status defines. Direct calls, routine values and
  `where` operations all reach the same checks.

The CLU entry takes one word per argument. It passes a bare `t` to C as a `clu_word`, a
64-bit unsigned integer. It decodes concrete arguments to their usual C types. The opaque
instance pointer follows `out` for procedures and `env` for iterators. Operations on a generic
cluster receive it even when they declare no additional parameters.

### A generic native procedure

The C library includes `demo.h` and defines `demo_max` against the generated helpers.

```c
#include "demo.h"

clu_status demo_max(clu_slot *out, const clu_instance *inst, clu_word a, clu_word b)
{
    clu_slot tmp[demo_max_call_t_lt_out_slots];
    clu_status s = demo_max_call_t_lt(tmp, inst, a, b);
    if (s == CLU_FAILURE) {
        out[0].p = tmp[0].p;
        return s;
    }
    clu_store_word(out, demo_max_type_t(inst), tmp[0].b ? b : a);
    return CLU_NORMAL;
}
```

`demo_max_call_t_lt` loads the required routine from the slot the compiler assigned to `lt`.
It calls that routine with its own instance and checks the returned status. Since `lt` declares
no signals, only `CLU_NORMAL` and `CLU_FAILURE` are valid. On failure the message in
`tmp[0].p` goes straight to the caller. On success `tmp[0].b` selects the larger word.

`demo_max_type_t(inst)` returns the opaque descriptor for `t`. With it, `clu_store_word` writes
one byte for `max[char]` or eight for `max[real]`. The reverse operation, `clu_load_word`, reads
a callback result of type `t` without touching undefined bytes.

### A generic native iterator

A generic native iterator adds `body` and `env` before `inst` and yields values of type `t` through
`clu_store_word`. Here is `pair` in `demo.spc` and C.

```clu
pair = iter [t: type] (a, b: t) yields (t)
    native "demo_pair"
end pair
```

```c
#include "demo.h"

clu_status demo_pair(
    clu_slot *out, clu_body body, void *env, const clu_instance *inst, clu_word a, clu_word b)
{
    (void)out;
    clu_slot values[1];
    clu_store_word(values, demo_pair_type_t(inst), a);
    if (body(env, values) == CLU_STOP) {
        return CLU_NORMAL;
    }
    clu_store_word(values, demo_pair_type_t(inst), b);
    (void)body(env, values);
    return CLU_NORMAL;
}
```

The canonical entry in `demo.o` passes a checking body function to `demo_pair` so the wrapper
validates every yielded slot against `t` before the caller's loop body runs. When the loop leaves
early with `break`, `return`, `signal`, or an uncaught exception, `body(env, values)` returns
`CLU_STOP`. `demo_pair` skips the second yield, writes nothing to `out`, and returns `CLU_NORMAL`.

### Constant actuals and per-instance state

When a generic native routine or cluster takes constant parameters of `int`, `real`, `bool`,
`char`, `string`, or `null`, `cluck native` emits a typed accessor in `demo.h` for each constant
parameter, such as `demo_next_const_n(inst)` returning `int64_t` for `n: int`. Native code never
decodes tagged parameter slots directly.

CLU scopes `own` variables to each parameter instantiation (§13.5). Process-wide C globals and
`static` variables share state across every instantiation and violate that rule. Instead, native C
requests private per-instance storage through `clu_instance_state(inst, bytes)` keyed by `inst`.
For state shared across operations of a parameterized cluster, C passes the enclosing instance from
`clu_instance_cluster(inst)`. On first use for a given instance, libcluck allocates zeroed,
GC-scanned storage and attaches it to that instance. Later calls on the same instance receive the
same pointer. Because the collector scans that block, CLU values stored in it stay alive without
manual roots. If first-use allocation fails, `clu_instance_state` returns null and leaves the
pointer unset so the routine can return `clu_fail(out, NULL)` and a later call can retry. See
[native ABI](native-abi.md#generic-native-routines) for the full API, panic conditions, and
lifetime rules.

### Tracing `array[t]$copy` in libcluck

Built-in generic operations in libcluck share the same descriptor and routine-record model without
needing third-party `.spc` wrappers. Consider `array[t]$copy`, which requires
`where t has copy: proctype (t) returns (t)` and declares no signals.

1. At compile time, cluck checks that `t` provides `copy` with the required signature. On a direct
   call, the compiler passes `out`, the source array `a`, `t`'s type descriptor, and `t$copy`'s
   canonical `{entry, inst}` routine record to libcluck. When `array[t]$copy` is used as a routine
   value or passed in a `where` slot, libcluck interns a routine record whose word-ABI generic
   entry extracts that descriptor and `t$copy` record from its instance.
2. Following Appendix II.7, libcluck first makes a shallow copy with the same low bound and
   size. It allocates a scanned header, scanned eight-byte storage or pointer-free byte storage,
   and copies the live elements. An empty array needs no element calls. Allocation failure
   signals `failure("out of memory")`.
3. Libcluck walks that private copy in index order. A callback can mutate the original through
   an alias, even reallocating its storage. The private copy keeps the remaining elements alive
   and preserves their order.
4. For each element, libcluck loads one word, zero-extending a byte if needed. It calls the
   supplied entry with a local `clu_slot elem_out[1]`, the copy routine's instance and the word.
   On `CLU_NORMAL` it reads the result at the descriptor's width and replaces that element.
5. On `CLU_FAILURE`, libcluck forwards the message from `elem_out[0].p` and abandons the partial
   copy. Any other nonzero status calls `CLU_RT_bad_status`. Only after all elements succeed
   does libcluck publish the new array in `out[0].p` and return `CLU_NORMAL`.

## Acceptance cases

### Shared bodies and separate compilation

- Compile a caller from a specification whose formals have different names from those in
  the definition. Reverse the order of the restrictions and signals. Both objects must
  agree on the slots. Changing the payload type of a required signal must break the link.
- Compare an operation obtained through a generic caller with the same operation named in
  another file. Both paths must find the same routine record and see each other's `own`
  assignments. A different constant actual must start with fresh storage.
- Run `f[int](2)` from the opening example and check that it builds three instances. A
  failing lookup on the fourth level must be unreachable. Also exercise Figure 7's recursive
  list comparison with a cluster element type that supplies the required comparison.
- Run `force[int](box_it[any](box_it[int](7)))` and call `get_force[int]()` on the same box.
  Both must return 7. A boxed `cell[char]` must fail `force[char]` with status 2 and leave
  its result slot untouched. Recover it with `force[cell[char]]` and read it through `get`.
- In `cell[char]$fail_rep`, have the callback write a character into a scratch slot with
  nonzero high bytes. The caller must receive the zero-extended word. Reject the version
  of `fail_abs` that replaces the explicit handler with `resignal bad`.
- Give `buf[limit]` a forward reference to a constant equate, then introduce a cycle through
  a signature. Accept the first and diagnose the cycle in the second. Reject a hidden
  dependence on a formal even in an unused equate.
- Assign zero to a variable of type `t` in a nested loop and break. Reading it must succeed.
  Repeat with an empty iterator and an initially unset target. The read must raise
  `failure("uninitialized variable")`.
- Fail the second box allocation in a multiple assignment to existing `any` variables.
  Catch the failure and recover both original values with `force`. Repeat with loop variables
  and check that the iterator stops without executing the body or losing the failure.

### Native code and libcluck

- Return a null string or a null failure message from C. Verify that direct and indirect
  calls both abort, even with `when failure (*)`. As a control, call `clu_fail(out, NULL)`
  and verify that the handler runs. Yield a null string and verify the loop body never runs.
  A zero word from a CLU cluster represented by `int` must pass unchanged.
- Call `max[int](7, 42)` and `max[char]('a', 'z')` to cover eight-byte and one-byte `clu_store_word`
  stores. Reject `max[bool]` at compile time, and propagate a `failure` raised inside `t$lt` with
  its original message intact.
- Assign `max[int]` to a `proctype` variable, call it indirectly, and verify that `=` and `similar`
  identify two evaluations of `max[int]` across files. Compare `next[1]` with `next[2]` to check
  distinct instances with the same signature. An indirect call to `max[real]` must still abort
  on an invalid C status or an invalid `real` result.
- Iterate over `pair[char]` and `pair[string]`, leave a loop with `break` after the first yield to
  verify `CLU_STOP` skips the second yield and returns normally, and nest two `for` loops over
  `pair` to verify re-entrancy.
- Instantiate a generic native routine with two distinct constant actuals and with two distinct
  types. Verify that each instance reads its own constant actual, allocates its own zeroed
  GC-scanned state block on first use, and keeps CLU pointers in that block alive across garbage
  collection. Confirm that distinct instances have separate state and repeated calls to the same
  instance share state.
- Change the signature of `max` in `demo.spc`, rebuild `demo.o`, and link against an old C object
  compiled with the previous `demo.h`. Confirm that the link fails because the fingerprinted
  C symbol no longer matches.
- Run `array[t]$copy` on an empty `array[int]`, an `array[char]` in pointer-free storage, an
  `array[string]` in scanned storage, and a nested `array[array[int]]`, and verify that mutating an
  inner copied array leaves the original unchanged. Also test a cluster whose `t$copy` mutates the
  source array through an alias or signals `failure` mid-copy, and verify the failure propagates
  without corrupting memory.

## Compatibility

Use the same ABI version for compiled procedures, iterators, generic routines, cluster and type
descriptors, built-in operation records (`CLU_v1_`) and the runtime initializer (`CLU_RT_init_v1`).
Change them together when the calling convention changes, then rebuild all CLU objects and libcluck.

During development, rebuild all CLU objects and libcluck together after ABI changes. Older
v1 objects may omit required operation tables or use static records for constructed built-ins.
Older objects may also use type-qualified records for runtime procedures such as `now`.
Mixing the two names gives the same procedure two addresses, so equality across modules fails.
The linker cannot distinguish these objects from current v1 objects.

Existing unparameterized native routines keep their typed calling convention. The
[ABI rebuild rule](native-abi.md#scope) also covers their C implementations, even when they have no
generated binding and the linker accepts the old symbol.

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

### Boxing a formal

With `a: any := 7`, PCLU returns 7 for `force[int](force[any](a))`. The
[`box_it[t]` example](#type-inclusion-and-any) exposes a separate issue. PCLU accepts the
source, but the generated C for the conversion reads a global `t_ops`. Linking fails because
that symbol has no definition. The actual type is available through the procedure's own
block. Cluck gets the descriptor from `%inst` even when `t` requires no operations.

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
