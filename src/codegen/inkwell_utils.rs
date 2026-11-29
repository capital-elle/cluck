//! Small helpers over Inkwell's API that code generation shares.

use inkwell::intrinsics::Intrinsic;
use inkwell::types::BasicTypeEnum;
use inkwell::values::{AnyValueEnum, BasicValue, BasicValueEnum, FunctionValue};

use super::error::CodeGenError;
use super::CodeGenContext;

pub trait EnumToBasic {
    fn to_basic_value(&self) -> Result<BasicValueEnum<'_>, CodeGenError>;
}

impl<'ctx> EnumToBasic for AnyValueEnum<'ctx> {
    fn to_basic_value(&self) -> Result<BasicValueEnum<'_>, CodeGenError> {
        match self {
            // Convert if the value is an integer
            AnyValueEnum::IntValue(int_value) => Ok(int_value.as_basic_value_enum()),
            AnyValueEnum::FloatValue(float_value) => Ok(float_value.as_basic_value_enum()),
            AnyValueEnum::PointerValue(ptr_value) => Ok(ptr_value.as_basic_value_enum()),
            _ => Err(CodeGenError::UnsupportedType),
        }
    }
}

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
