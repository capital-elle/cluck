#[derive(Debug, PartialEq, Eq)]
pub enum SemanticError {
    UndefinedSymbol(String),
    DuplicateSymbol(String),
    TypeMismatch(String, String),
    InvalidState,
}
