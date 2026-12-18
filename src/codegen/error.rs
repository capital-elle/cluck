//! Error types returned by code generation.

use std::fmt;

use crate::semantic::sem_tree;

#[derive(Debug, Clone, PartialEq, Eq)]
//TODO: Rationalize these errors so that their use is consistent throughout the compiler.
pub enum CodeGenError {
    SymbolAlreadyDefined(String),
    SymbolNotFoundInScope(String),
    LLVMError(String),
    BuildFailed(String),
    VerificationFailed,
    UnsupportedType,
    RequiredOperation,
    Unimplemented,
    ParameterizedStartUp,
    /// `start_up` declares arguments, which the platform `main` shim cannot supply.
    StartUpTakesArguments(usize),
    /// `start_up` declares this many results, but its result becomes the exit status, so it can
    /// have at most one.
    MultiResultStartUp(usize),
    /// `start_up` declares a single non-`int` result, which cannot become the `i32` exit status.
    NonIntStartUpReturn(sem_tree::TypeSpec),
}

impl fmt::Display for CodeGenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodeGenError::SymbolAlreadyDefined(name) => {
                write!(f, "symbol '{name}' already defined")
            }
            CodeGenError::SymbolNotFoundInScope(name) => {
                write!(f, "symbol '{name}' not found in scope")
            }
            CodeGenError::LLVMError(msg) => write!(f, "LLVM error: {msg}"),
            CodeGenError::BuildFailed(msg) => write!(f, "build failed: {msg}"),
            CodeGenError::VerificationFailed => write!(f, "function verification failed"),
            CodeGenError::RequiredOperation => f.write_str("calling or loading a where operation is not yet supported"),
            CodeGenError::UnsupportedType => write!(f, "unsupported type"),
            CodeGenError::Unimplemented => write!(f, "unimplemented"),
            CodeGenError::ParameterizedStartUp => f.write_str("start_up cannot be parameterized"),
            CodeGenError::StartUpTakesArguments(args) => {
                let noun = if *args == 1 { "argument" } else { "arguments" };
                write!(
                    f,
                    "start_up takes {args} {noun}; expected no arguments for the program entry point"
                )
            }
            CodeGenError::MultiResultStartUp(results) => write!(
                f,
                "start_up returns {results} values; expected at most one result for the process exit status"
            ),
            CodeGenError::NonIntStartUpReturn(typ) => write!(
                f,
                "start_up returns {typ}; expected Int or no result for the process exit status"
            ),
        }
    }
}

impl std::error::Error for CodeGenError {}

impl From<inkwell::builder::BuilderError> for CodeGenError {
    fn from(error: inkwell::builder::BuilderError) -> Self {
        Self::LLVMError(format!("{error:?}"))
    }
}
