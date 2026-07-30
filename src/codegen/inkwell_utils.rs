//! Convert Inkwell's general value enum into basic values used by code generation.

use inkwell::values::{AnyValueEnum, BasicValue, BasicValueEnum};

use super::error::CodeGenError;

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
