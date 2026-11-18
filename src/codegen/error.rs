//! Error types returned by code generation.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
//TODO: Rationalize these errors so that their use is consistent throughout the compiler.
pub enum CodeGenError {
    SymbolAlreadyDefined(String),
    SymbolNotFoundInScope(String),
    LLVMError(String),
    BuildFailed(String),
    VerificationFailed,
    UnsupportedType,
    Unimplemented,
    /// A routine body produced no statements, so codegen had no value to return.
    EmptyRoutineBody,
    /// An operator reached a codegen helper that doesn't know how to handle it.
    InvalidOperator(String),
    /// `start_up` declares this many results, but its result becomes the exit status, so it can
    /// have at most one.
    MultiResultStartUp(usize),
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
            CodeGenError::UnsupportedType => write!(f, "unsupported type"),
            CodeGenError::Unimplemented => write!(f, "unimplemented"),
            CodeGenError::EmptyRoutineBody => {
                write!(f, "routine body produced no value to return")
            }
            CodeGenError::InvalidOperator(op) => write!(f, "invalid operator: {op}"),
            CodeGenError::MultiResultStartUp(results) => write!(
                f,
                "start_up returns {results} values; expected at most one result for the process exit status"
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
