/// Selection of error types that can be returned by the code generator.
///

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeGenError {
    LLVMError(String),
    BuildFailed(String),
    VerificationFailed,
    Unimplemented,
}
