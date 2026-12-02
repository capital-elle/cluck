//! Inline code for the `null` operations (Appendix II, section 1).

use inkwell::values::{AnyValue, AnyValueEnum};

use super::error::CodeGenError;
use super::CodeGenContext;
use crate::semantic::builtins::NullOp;

pub fn emit_null_op<'ctx>(
    op: NullOp,
    _args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    // `null` is a single-value type whose `i1` placeholder carries no value; callers have already
    // evaluated the arguments, so the result is a constant.
    let bool_type = context.context.bool_type();
    let result = match op {
        NullOp::Equal => bool_type.const_all_ones(),
        NullOp::Copy => bool_type.const_zero(),
    };
    Ok(result.as_any_value_enum())
}
