//! Cluck is an LLVM-based compiler for the CLU programming language.
//!
//! The crate is split into this library, which owns the whole compiler
//! pipeline (lex → parse → semantic analysis → codegen → object output),
//! and a thin `main.rs` binary that owns CLI parsing and the top-level
//! driver loop.

use clap::Parser;

pub mod back_end;
pub mod codegen;
pub mod error;
pub mod front_end;
pub mod lex;
pub mod parser;
pub mod semantic;

pub use error::CluckError;

#[cfg(test)]
mod testing;

/// Command-line options for the compiler; parsed by the binary in `main.rs`.
#[derive(Parser, Debug)]
#[command(name = "cluck", version = "0.1.0")]
pub struct Cli {
    /// Stop the compiler after the lexing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub lex: bool,
    /// Stop the compiler after the parsing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub parse: bool,
    #[arg(short, long, hide = true)]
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
    #[arg(long("dst"), hide = true)]
    pub dump_semantic_tree: bool,
    #[arg(long("dlib"), hide = true)]
    pub dump_lib: bool,

    #[arg(long("no-write"))]
    pub no_write: bool,

    #[arg(long("dir"), hide = true)]
    pub dump_llir: bool,

    pub files: Vec<String>,
}
