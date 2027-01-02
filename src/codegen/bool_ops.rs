//! Inline code for the `bool` operations (Appendix II, section 2).

use inkwell::IntPredicate;
use inkwell::values::{AnyValue, AnyValueEnum};

use super::CodeGenContext;
use super::error::CodeGenError;
use crate::semantic::builtins::BoolOp;

pub fn emit_bool_op<'ctx>(
    op: BoolOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    for arg in args {
        if !matches!(arg, AnyValueEnum::IntValue(value) if value.get_type().get_bit_width() == 1) {
            return Err(CodeGenError::UnsupportedType);
        }
    }
    let builder = &context.builder;
    let arg = |i: usize| args[i].into_int_value();
    let result = match op {
        BoolOp::And => builder.build_and(arg(0), arg(1), "and")?,
        BoolOp::Or => builder.build_or(arg(0), arg(1), "or")?,
        BoolOp::Not => builder.build_not(arg(0), "not")?,
        BoolOp::Equal => builder.build_int_compare(IntPredicate::EQ, arg(0), arg(1), "equal")?,
        BoolOp::Copy => arg(0),
    };
    Ok(result.as_any_value_enum())
}
