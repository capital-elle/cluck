//! Cluck -- the "CLU Compiler (kinda)" -- is an LLVM-based compiler for the CLU
//! programming language.
//!
//! The crate is split into this library, which owns the whole compiler
//! pipeline (lex → parse → semantic analysis → codegen → object output),
//! and a thin `main.rs` binary that owns CLI parsing and the top-level
//! driver loop.

use clap::{Parser, ValueEnum};
use std::path::PathBuf;

pub mod back_end;
pub mod codegen;
mod decimal;
pub mod driver;
pub mod error;
pub mod front_end;
pub mod lex;
pub mod link;
pub mod parser;
pub mod semantic;

pub use error::CluckError;

#[cfg(test)]
mod testing;

/// Optimization level for both LLVM passes and machine code generation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum OptLevel {
    #[value(name = "0")]
    O0,
    #[value(name = "1")]
    O1,
    #[default]
    #[value(name = "2")]
    O2,
    #[value(name = "3")]
    O3,
}

/// Command-line options for the compiler; parsed by the binary in `main.rs`.
#[derive(Parser, Debug, Default)]
#[command(name = "cluck", version)]
pub struct Cli {
    /// Stop the compiler after the lexing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub lex: bool,
    /// Stop the compiler after the parsing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub parse: bool,
    /// Stop the compiler after semantic analysis.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub semantic: bool,
    /// Stop the compiler after the codegen phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub codegen: bool,
    /// Whether we should dump the tokens to the console.
    #[arg(long("dl"), hide = true)]
    pub dump_lex: bool,
    /// Whether we should dump the parse tree to the console.
    #[arg(long("dp"), hide = true)]
    pub dump_parse: bool,
    /// Dump the semantically analyzed tree.
    #[arg(long("dst"), hide = true)]
    pub dump_semantic_tree: bool,
    /// Dump the compiler's procedure library.
    #[arg(long("dlib"), hide = true)]
    pub dump_lib: bool,

    /// Run the compiler without writing object or assembly files.
    #[arg(long("no-write"))]
    pub no_write: bool,

    /// Dump generated LLVM IR to standard output.
    #[arg(long("dir"), hide = true)]
    pub dump_llir: bool,

    /// Also emit target assembly alongside the object file.
    #[arg(long)]
    pub emit_assembly: bool,

    /// Set the LLVM optimization level.
    #[arg(
        short = 'O',
        long,
        value_name = "LEVEL",
        value_enum,
        default_value_t,
        overrides_with = "opt_level"
    )]
    pub opt_level: OptLevel,

    /// CLU source files to compile.
    pub files: Vec<PathBuf>,
}
