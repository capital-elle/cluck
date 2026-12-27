# Classic CLU conformance

Run these checks against the [1979 CLU Reference Manual](../../../clu_docs/clu_reference_manual.pdf)
from the repository root. Cargo does not rebuild libcluck.

```sh
cmake -S runtime -B runtime/build -DCLUCK_WERROR=ON
cmake --build runtime/build --target cluck
CLUCK_RUNTIME_DIR="$PWD/runtime/build" cargo test --test programs classic::
```

The [compiler CI jobs](../../../.github/workflows/ci.yml) already run these tests with
`cargo test` on Linux and macOS. They use the current compiler with no special language mode.
Keep extension tests outside this module so adding an operation never changes the expected set.

## Signatures in Appendices II and III

[signatures.clu](signatures.clu) binds 294 routine values to explicit procedure and iterator
types. The list comes from the manual, independently of the compiler's tables. A missing name,
wrong argument, result, yield or signal payload fails compilation. Linking checks that the
routine values can be built with libcluck. The assignments never call those routines.

- Arrays and sequences use `char`. Records, structures, oneofs and variants use `y: int, x: char`
  and select the `x` operations. Both components supply `equal`, `similar`, `copy`, `encode` and
  `decode`. For example, `similar1` requires component equality and `fill_copy` requires copying.
- The procedure and iterator types have distinct results or yields and signals. Implicit
  constructors have no public `create` operation in II.9, II.10 and II.13.
- [Negative tests](mod.rs) check II.14's example of `array[any]$copy` and a `stream$open`
  binding that expects `not_possible(int)` in place of `not_possible(string)`. Another gives an
  element type `similar` alone. That cannot satisfy `array$similar1`, which requires `equal`.

## Programs and observable results

Each original Appendix IV exercise uses a no-argument `start_up` and writes to standard output.
[The harness](mod.rs) checks the exit status and both output streams.

- [IV.1](priority_queue.clu) uses a sorted array in a generic cluster to keep the example small.
  Removing the best item moves the low bound. The driver reinserts it, drains duplicate priorities
  in both orders with `int$lt` and `int$gt`, then catches `empty`.
  It makes no claim about the manual's heap complexity.
- [IV.2](formatter.clu) reads standard input, wraps single-spaced words at eight columns and
  handles `.br`, `.nf` and `.fi`. Unknown and missing commands report line numbers on standard
  error without flushing pending text. The exercise omits justification, tabs and pagination.
- [IV.3](substitution.clu) uses fixed strings and rules in place of file prompts and rule parsing.
  On `aba!ba`, `ab` wins over `a`, then the remaining letters swap once, giving `Xb!ab`.

The other programs check a stale callback type across separately compiled modules (§4),
[skipped indirect calls](short_circuit.clu) in equates and procedure bodies (§§8.3.2 and 10.8), and
[nested loop exits](word_count.clu) over a real file (§§11.5 and 12.4). The word counter
handles a missing file, skips comments with `break` and leaves the next line unread on `exit`.

## Interpretations and implementation choices

- [Real remainder](../../../clu_docs/README.md) has no signature in II.4 despite §7.4 listing it.
  Cluck follows II.4 and rejects it.
- In III.4 the two descriptions of `stream$empty` disagree. The examples follow the first
  sentence, which returns true at end of input.
- Section 8.3.2 permits constant calls to built-in operations but leaves indirect selection
  implicit. Cluck applies §10.8 to equates and accepts a built-in selected from a constant
  sequence. It checks the types in a skipped operand without evaluating the division by zero.
- II.14 gives `any` no operations despite III.6's general wording. Routine types
  expose [image operations](../../../cluck_internals/image-streams.md) that signal `not_possible`.
- The suite leaves temporary name collisions and concurrent append behavior open.
  `file_name$make_temp` generates a unique name with ordinary open semantics.
  [Text streams](../../../cluck_internals/text-streams.md) share files without locking.
  Image writers take an advisory lock.

## Extensions

Section 2.1 classifies `stream` and `istream` as library types. III.6 requires `encode` and
`decode` for built-in types, `file_name` and `date`. The four additional stream signatures
live in the [file tests](../files.rs), which verify that they signal `not_possible` without
transferring bytes.

[Time zone operations](../../../clu_docs/library/dates.md) and the
[variant assignment helpers](../tagged_unions.rs) have separate coverage. They add no
requirements to the classic inventory.
