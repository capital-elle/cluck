//! Inline code for the `int` operations (Appendix II, section 3).
//!
//! Signals aren't implemented yet, so an operation that would signal aborts the program with
//! `llvm.trap` instead.

use inkwell::values::{AnyValue, AnyValueEnum, IntValue};
use inkwell::IntPredicate;

use super::error::CodeGenError;
use super::expression::{intrinsic_function, trap_function};
use super::CodeGenContext;
use crate::semantic::builtins::IntOp;

pub fn emit_int_op<'ctx>(
    op: IntOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let arg = |i: usize| args[i].into_int_value();
    let result = match op {
        IntOp::Add => checked(context, "llvm.sadd.with.overflow", arg(0), arg(1), "add")?,
        IntOp::Sub => checked(context, "llvm.ssub.with.overflow", arg(0), arg(1), "sub")?,
        IntOp::Mul => checked(context, "llvm.smul.with.overflow", arg(0), arg(1), "mul")?,
        IntOp::Minus => negate(context, arg(0), "minus")?,
        IntOp::Lt => compare(context, IntPredicate::SLT, arg(0), arg(1), "lt")?,
        IntOp::Le => compare(context, IntPredicate::SLE, arg(0), arg(1), "le")?,
        IntOp::Ge => compare(context, IntPredicate::SGE, arg(0), arg(1), "ge")?,
        IntOp::Gt => compare(context, IntPredicate::SGT, arg(0), arg(1), "gt")?,
        IntOp::Equal => compare(context, IntPredicate::EQ, arg(0), arg(1), "equal")?,
        IntOp::Copy => arg(0),
        IntOp::Div | IntOp::Mod | IntOp::Power => return Err(CodeGenError::Unimplemented),
    };
    Ok(result.as_any_value_enum())
}

fn zero<'ctx>(context: &CodeGenContext<'ctx>) -> IntValue<'ctx> {
    context.context.i64_type().const_zero()
}

fn negate<'ctx>(
    context: &CodeGenContext<'ctx>,
    val: IntValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    checked(context, "llvm.ssub.with.overflow", zero(context), val, name)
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

/// Apply one of LLVM's `*.with.overflow` intrinsics, aborting if it overflows.
fn checked<'ctx>(
    context: &CodeGenContext<'ctx>,
    intrinsic: &str,
    lhs: IntValue<'ctx>,
    rhs: IntValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let function = intrinsic_function(context, intrinsic, &[context.context.i64_type().into()])?;
    let builder = &context.builder;
    let pair = builder
        .build_call(function, &[lhs.into(), rhs.into()], name)?
        .try_as_basic_value()
        .basic()
        .ok_or_else(|| CodeGenError::BuildFailed(format!("{intrinsic} returned no value")))?
        .into_struct_value();
    let result = builder
        .build_extract_value(pair, 0, &format!("{name}.result"))?
        .into_int_value();
    let overflowed = builder
        .build_extract_value(pair, 1, &format!("{name}.overflowed"))?
        .into_int_value();
    trap_if(context, overflowed, &format!("{name}.overflow"))?;
    Ok(result)
}

/// Abort the program if `condition` is true, and continue in a new block otherwise.
pub fn trap_if<'ctx>(
    context: &CodeGenContext<'ctx>,
    condition: IntValue<'ctx>,
    name: &str,
) -> Result<(), CodeGenError> {
    let builder = &context.builder;
    let function = builder
        .get_insert_block()
        .and_then(|block| block.get_parent())
        .ok_or_else(|| CodeGenError::BuildFailed("builder has no function".to_owned()))?;
    let trap = trap_function(context)?;
    let trap_bb = context.context.append_basic_block(function, name);
    let continue_bb = context
        .context
        .append_basic_block(function, &format!("{name}.ok"));
    builder.build_conditional_branch(condition, trap_bb, continue_bb)?;
    builder.position_at_end(trap_bb);
    builder.build_call(trap, &[], "")?;
    builder.build_unreachable()?;
    builder.position_at_end(continue_bb);
    Ok(())
}
