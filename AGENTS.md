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

## Validation

LLVM 17 is required by Inkwell. If builds fail while locating or linking LLVM,
check the local LLVM 17 installation before changing compiler code.

Before considering a change complete, run:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

All three commands must pass.

## Language Documentation

Since CLU isn't a well known language, it sometimes can be hard to know about the
way the language is intended to work.  clu_docs is the library of reference materials
containing the language reference as well as a BNF version of the language's grammar.
