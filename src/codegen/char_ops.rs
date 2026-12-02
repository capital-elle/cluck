//! Inline code for the `char` operations (Appendix II, section 5).
//!
//! Signals aren't implemented yet, so `i2c` aborts the program with `llvm.trap` when its argument
//! is outside `0..=255`.

use inkwell::values::{AnyValue, AnyValueEnum, IntValue};
use inkwell::IntPredicate;

use super::error::CodeGenError;
use super::inkwell_utils::trap_if;
use super::CodeGenContext;
use crate::semantic::builtins::CharOp;

pub fn emit_char_op<'ctx>(
    op: CharOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let arg = |i: usize| args[i].into_int_value();
    let result = match op {
        CharOp::I2c => i2c(context, arg(0))?,
        CharOp::C2i => builder.build_int_z_extend(arg(0), context.context.i64_type(), "c2i")?,
        CharOp::Lt => compare(context, IntPredicate::ULT, arg(0), arg(1), "lt")?,
        CharOp::Le => compare(context, IntPredicate::ULE, arg(0), arg(1), "le")?,
        CharOp::Ge => compare(context, IntPredicate::UGE, arg(0), arg(1), "ge")?,
        CharOp::Gt => compare(context, IntPredicate::UGT, arg(0), arg(1), "gt")?,
        CharOp::Equal => compare(context, IntPredicate::EQ, arg(0), arg(1), "equal")?,
        CharOp::Copy => arg(0),
    };
    Ok(result.as_any_value_enum())
}

fn i2c<'ctx>(
    context: &CodeGenContext<'ctx>,
    value: IntValue<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let out_of_range = context.builder.build_int_compare(
        IntPredicate::UGT,
        value,
        context.context.i64_type().const_int(u8::MAX.into(), false),
        "i2c.out_of_range",
    )?;
    trap_if(context, out_of_range, "i2c.illegal_char")?;
    Ok(context
        .builder
        .build_int_truncate(value, context.context.i8_type(), "i2c")?)
}

fn compare<'ctx>(
    context: &CodeGenContext<'ctx>,
    predicate: IntPredicate,
    lhs: IntValue<'ctx>,
    rhs: IntValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    Ok(context
        .builder
        .build_int_compare(predicate, lhs, rhs, name)?)
}
