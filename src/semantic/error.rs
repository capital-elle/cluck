use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum SemanticError {
    UndefinedSymbol(String),
    DuplicateSymbol(String),
    TypeMismatch(String, String),
    /// Syntax that parses fine but isn't handled by semantic analysis yet (e.g. invoking a
    /// non-identifier target, or array constructors).
    Unsupported(String),
    InvalidState,
}

impl fmt::Display for SemanticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SemanticError::UndefinedSymbol(name) => write!(f, "undefined symbol '{name}'"),
            SemanticError::DuplicateSymbol(name) => write!(f, "duplicate symbol '{name}'"),
            SemanticError::TypeMismatch(got, want) => {
                write!(f, "type mismatch: expected {want}, got {got}")
            }
            SemanticError::Unsupported(what) => write!(f, "unsupported: {what}"),
            SemanticError::InvalidState => write!(f, "invalid compiler state"),
        }
    }
}

impl std::error::Error for SemanticError {}
