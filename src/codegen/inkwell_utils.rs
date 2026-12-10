//! Small helpers over Inkwell's API that code generation shares.

use inkwell::intrinsics::Intrinsic;
use inkwell::types::BasicTypeEnum;
use inkwell::values::FunctionValue;

use super::error::CodeGenError;
use super::CodeGenContext;

/// Declare (or find) an LLVM intrinsic in the module.
pub(super) fn intrinsic_function<'ctx>(
    context: &CodeGenContext<'ctx>,
    name: &str,
    overload_types: &[BasicTypeEnum<'ctx>],
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    Intrinsic::find(name)
        .and_then(|intrinsic| intrinsic.get_declaration(&context.module, overload_types))
        .ok_or_else(|| CodeGenError::LLVMError(format!("LLVM intrinsic {name} is unavailable")))
}
