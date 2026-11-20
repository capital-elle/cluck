# cluck contributor guide

`cluck` -- the "CLU Compiler (kinda)" -- is a Rust compiler for the CLU
programming language. It uses `logos` for lexing and Inkwell/LLVM 22.1 for code
generation.

## Compiler pipeline

Language-feature work can affect each of these stages. Implement and test the
feature one stage at a time, rather than changing the whole pipeline at once.

1. Lexing (`src/lex`): `logos` converts source text into tokens.
2. Parsing (`src/parser`): a hand-written recursive-descent parser produces the
   parser AST.
3. Procedure library (`src/semantic/library.rs`): after all files are parsed,
   procedure signatures are registered so calls can resolve across source files.
4. Semantic analysis (`src/semantic`): the analyzer turns the parser AST into a
   typed semantic tree and reports type and name errors.
5. Desugaring (`src/semantic/desugar.rs`): syntactic sugar is simplified before
   code generation.
6. Code generation (`src/codegen`): Inkwell produces LLVM IR and object output.

## Core Philosophy

- Compiler code will be reviewed by a human. Keep changes small, focused, and
  well-defined. For larger language features, prefer breaking the work into
  individual commits.
- Add language features one compiler stage at a time. Each stage should be its
  own commit when commits are requested.
- Compiler tests use the `insta` crate. New functionality must have both valid
  and error coverage where applicable.

## Tests and snapshots

- Test fixtures live alongside their stage, for example
  `src/parser/test_inputs`, `src/semantic/test_inputs`, and
  `src/codegen/test_inputs`. Snapshots live in the corresponding `snapshots`
  directories.
- Add fixtures and snapshots at the stage where behaviour is introduced. For a
  language feature, cover successful programs and expected diagnostics.
- Run tests normally first. Only set `INSTA_UPDATE=always` when a requested
  change intentionally updates snapshots, then review every snapshot diff.
- Do not modify snapshots without a corresponding fixture or behaviour change.

## Working conventions

- Inspect adjacent implementation and tests before editing; follow existing AST,
  diagnostic, and snapshot conventions.
- Preserve unrelated working-tree changes.
- Do not create commits unless explicitly requested. When asked to commit a
  multi-stage change, keep the stage-by-stage commits described above.

## Runtime memory (libcluck)

libcluck, the runtime in the `cluck-std-lib` repository, always uses the bdwgc
garbage collector. CLU has no way to free an object, so any other allocation of
a CLU value leaks for the life of the program.

- Allocate every string, array and other CLU object with `GC_MALLOC` (if it can
  hold pointers) or `GC_MALLOC_ATOMIC` (if it can't). Grow with `GC_REALLOC`.
  Never use `malloc`, `calloc`, `realloc` or `new` for them. Placement `new`
  into GC memory is fine.
- Never keep the only pointer to a GC object in memory the collector doesn't
  scan.
- Generated code must not allocate CLU objects itself. It calls libcluck, and
  the generated `main` calls `CLU_RT_init` before `start_up`.
- If existing code allocates outside the GC, report it as a defect. Don't copy
  the pattern.

## Code review

- Apply these checks where relevant to the diff. Separate introduced defects
  from pre-existing issues, and do not report hypothetical concerns as findings
  without a concrete failure scenario.
- Trace changed behavior through its callers and downstream compiler stages.
  Respect the intended stage of a feature; explicitly deferred implementation
  is not itself a defect.
- Check language semantics against `clu_docs` rather than inferring intended
  behavior from existing code or fixtures. Flag ambiguity explicitly.
- Review feature interactions, including new behavior inside nested
  conditionals and loops, procedure calls, short-circuit expressions, and
  desugared expressions. Isolated feature tests can miss composition bugs.
- Check evaluation order and frequency. Transformations must preserve side
  effects, evaluate operands the correct number of times, and avoid evaluating
  skipped branches.
- Check representation boundaries where semantic types become LLVM values:
  signedness, integer widths, pointer conversions, argument and return types,
  and runtime calling conventions.
- When changing a shared helper such as `terminates()`, inspect every consumer
  and verify that its assumptions still hold.
- Review error paths as carefully as successful paths. For every mutation of
  compiler state (scope and loop stacks, current procedure, symbol tables, or
  collected invocations), identify the invariant and trace every exit,
  including `?`, early returns, and nested failures. Check that required cleanup
  occurs before an error propagates.
- Check public API behavior across repeated calls and reuse after errors.
  Inspect current callers, but do not assume their usage is the only supported
  usage unless the API documents or enforces that restriction.
- For control-flow changes, check nested constructs, branch target selection,
  terminators, merge blocks, and unreachable statements. LLVM verification and
  snapshots alone do not prove runtime behavior; use focused execution checks
  where they can distinguish correct behavior from plausible-looking IR.
- Test suspected defects with a minimal reproducer when practical. For state
  cleanup issues, check both the immediate failure and a subsequent operation
  on the same instance, including preservation of pre-existing state.
- Challenge the tests: identify plausible incorrect implementations that would
  still pass, and add distinguishing cases when appropriate. Include boundary
  values, expected diagnostics, and source locations where relevant.
- Report concrete defects with a trigger, consequence, and source location.
  Distinguish issues reachable by current callers from latent public API bugs,
  and explain their practical impact. Keep optional coverage suggestions
  separate from correctness findings; passing tests do not replace inspection
  of untested paths.

## Validation

LLVM 22.1 is required by Inkwell. If builds fail while locating or linking LLVM,
check the local LLVM 22.1 installation before changing compiler code.

Before considering a change complete, run:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

All three commands must pass.

## Language Documentation

Because CLU is not a well-known language, its intended behavior can be hard to
determine. clu_docs is the library of reference materials containing the language
reference as well as a BNF version of the language's grammar.
