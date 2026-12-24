# cluck contributor guide

`cluck` -- the "CLU Compiler (kinda)" -- is a Rust compiler for the CLU programming language. It
uses `logos` for lexing and Inkwell/LLVM 22.1 for code generation.

## Compiler pipeline

Language-feature work can affect each of these stages. Implement and test the feature one stage at a
time, rather than changing the whole pipeline at once.

1. Lexing (`src/lex`): `logos` converts source text into tokens.
2. Parsing (`src/parser`): a hand-written recursive-descent parser produces the parser AST.
3. Procedure library (`src/semantic/library.rs`): after all files are parsed, procedure signatures
   are registered so calls can resolve across source files.
4. Semantic analysis (`src/semantic`): the analyzer turns the parser AST into a typed semantic tree
   and reports type and name errors.
5. Desugaring (`src/semantic/desugar.rs`): syntactic sugar is simplified before code generation.
6. Code generation (`src/codegen`): Inkwell produces LLVM IR and object output.

## Core Philosophy

- Compiler code will be reviewed by a human. Keep changes small, focused, and well-defined. For
  larger language features, prefer breaking the work into individual commits.
- Add language features one compiler stage at a time. Each stage should be its own commit when
  commits are requested.
- Compiler tests use the `insta` crate. New functionality must have both valid and error coverage
  where applicable.

## Tests and snapshots

- Test fixtures live alongside their stage, for example `src/parser/test_inputs`,
  `src/semantic/test_inputs`, and `src/codegen/test_inputs`. Snapshots live in the corresponding
  `snapshots` directories.
- Add fixtures and snapshots at the stage where behaviour is introduced. For a language feature,
  cover successful programs and expected diagnostics.
- Run tests normally first. Only set `INSTA_UPDATE=always` when a requested change intentionally
  updates snapshots, then review every snapshot diff.
- Do not modify snapshots without a corresponding fixture or behaviour change.
- Runtime tests use googletest, in `runtime/src/<suite>_test.cpp`. End-to-end tests in `tests/`
  compile CLU programs and link them against the real libcluck.

## Working conventions

- Inspect adjacent implementation and tests before editing; follow existing AST, diagnostic, and
  snapshot conventions.
- Preserve unrelated working-tree changes.
- Do not create commits unless explicitly requested. When asked to commit a multi-stage change, keep
  the stage-by-stage commits described above.

## Runtime (libcluck)

libcluck, in `runtime/`, is the C++20 runtime that every compiled CLU program links against. Its
symbols are `CLU_RT_*` functions with C linkage, which generated code calls directly.
`src/semantic/builtins.rs` documents the contract: symbol names, value encoding and the string
layout. libcluck builds against the native ABI header in `include/clu/abi.h`, which
`cluck_internals/native-abi.md` specifies.

Register built-in type operations in the family modules under `src/semantic/builtins/`.
`table()` in `src/semantic/builtins.rs` combines the family tables. Register top-level runtime
procedures in `RUNTIME_PROCS` in `src/semantic/library.rs`. Keep the compiler registration,
runtime function and tests for both sides in the same change.

### Always use the garbage collector

CLU has no way to free an object, so every CLU value that libcluck allocates must come from the
bdwgc garbage collector. Any other allocation leaks for the life of the program.

- Allocate objects that can hold pointers with `GC_MALLOC`. These include array headers and 8-byte
  element storage, which may hold strings or arrays.
- Allocate pointer-free objects with `GC_MALLOC_ATOMIC`. These include strings and 1-byte element
  storage.
- Grow with `GC_REALLOC`, which keeps the object's kind.
- Never use `malloc`, `calloc`, `realloc` or `new` for runtime objects. Placement `new` into GC
  memory is fine.
- Never keep the only pointer to a GC object in memory the collector doesn't scan, such as
  `malloc`'d storage or a pointer-free GC object. The collector would free it while it is still in
  use.
- Generated code must not allocate CLU objects itself. It calls libcluck.
- `CLU_RT_init_v1` starts the collector. The generated `main` calls it before `start_up`, and each
  runtime test binary calls it through `runtime/src/test_runtime.cpp`.
- Runtime tests check allocation kinds with `cluck::test::gc_kind` from `runtime/src/test_gc.h`.
- If existing code allocates outside the GC, report it as a defect. Don't copy the pattern.

### No exceptions across the C boundary

Runtime functions are called from generated code that has no C++ exception handling. Report every
failure through the function's own abort path, and don't call anything that can throw, such as
`std::string` or `std::vector` growth.

## Code review

- Apply these checks where relevant to the diff. Separate introduced defects from pre-existing
  issues, and do not report hypothetical concerns as findings without a concrete failure scenario.
- Trace changed behavior through its callers and downstream compiler stages. Respect the intended
  stage of a feature; explicitly deferred implementation is not itself a defect.
- Check language semantics against `clu_docs` rather than inferring intended behavior from existing
  code or fixtures. Flag ambiguity explicitly.
- Review feature interactions, including new behavior inside nested conditionals and loops,
  procedure calls, short-circuit expressions, and desugared expressions. Isolated feature tests can
  miss composition bugs.
- Check evaluation order and frequency. Transformations must preserve side effects, evaluate
  operands the correct number of times, and avoid evaluating skipped branches.
- Check representation boundaries where semantic types become LLVM values: signedness, integer
  widths, pointer conversions, argument and return types, and runtime calling conventions.
- When changing a shared helper such as `terminates()`, inspect every consumer and verify that its
  assumptions still hold.
- Review error paths as carefully as successful paths. For every mutation of compiler state (scope
  and loop stacks, current procedure, symbol tables, or collected invocations), identify the
  invariant and trace every exit, including `?`, early returns, and nested failures. Check that
  required cleanup occurs before an error propagates.
- Check public API behavior across repeated calls and reuse after errors. Inspect current callers,
  but do not assume their usage is the only supported usage unless the API documents or enforces
  that restriction.
- For control-flow changes, check nested constructs, branch target selection, terminators, merge
  blocks, and unreachable statements. LLVM verification and snapshots alone do not prove runtime
  behavior; use focused execution checks where they can distinguish correct behavior from
  plausible-looking IR.
- Test suspected defects with a minimal reproducer when practical. For state cleanup issues, check
  both the immediate failure and a subsequent operation on the same instance, including preservation
  of pre-existing state.
- Challenge the tests: identify plausible incorrect implementations that would still pass, and add
  distinguishing cases when appropriate. Include boundary values, expected diagnostics, and source
  locations where relevant.
- Report concrete defects with a trigger, consequence, and source location. Distinguish issues
  reachable by current callers from latent public API bugs, and explain their practical impact. Keep
  optional coverage suggestions separate from correctness findings; passing tests do not replace
  inspection of untested paths.

## Validation

LLVM 22.1 is required by Inkwell. If builds fail while locating or linking LLVM, check the local
LLVM 22.1 installation before changing compiler code.

Before considering a change complete, run:

```sh
cmake -S runtime -B runtime/build -DCLUCK_WERROR=ON
cmake --build runtime/build
ctest --test-dir runtime/build
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

All of these must pass. Build the runtime in its own build directory, never in the source tree.
`cargo test` links `runtime/build/libcluck.a`, or the one in `CLUCK_RUNTIME_DIR` when that is set,
but Cargo doesn't rebuild it, so run `cmake --build runtime/build` again after changing the runtime.
CI builds and tests the runtime with both gcc and clang, so a runtime change must build without
warnings under both.

## Language Documentation

Because CLU is not a well-known language, its intended behavior can be hard to determine. clu_docs
is the library of reference materials containing the language reference as well as a BNF version of
the language's grammar.

## Designs

We have a library of designs that we want to make sure the code that gets written adheres to. These
docs live in cluck_internals. Be sure to follow those decisions and understand the reasoning behind
them when changing cluck.
