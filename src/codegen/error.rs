/// Selection of error types that can be returned by the code generator.
///

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeGenError {
    LLVMError(String),
    BuildFailed(String),
    VerificationFailed,
    UnsupportedType,
    Unimplemented,
}
