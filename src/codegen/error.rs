/// Selection of error types that can be returned by the code generator.
///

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
}
