//! Inline code for the `int` operations (Appendix II, section 3).
//!
//! Signals aren't implemented yet, so an operation that would signal aborts the program with
//! `llvm.trap` instead.

use inkwell::values::{AnyValue, AnyValueEnum, IntValue};
use inkwell::IntPredicate;

use super::error::CodeGenError;
use super::expression::{codegen_int_power, intrinsic_function, trap_function};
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
        IntOp::Div => euclidean_div(context, arg(0), arg(1))?,
        IntOp::Mod => euclidean_mod(context, arg(0), arg(1))?,
        IntOp::Power => return codegen_int_power(context, arg(0), arg(1)),
    };
    Ok(result.as_any_value_enum())
}

// div and mod are Euclidean: the remainder is in [0, |divisor|) whatever the operands' signs
// (Appendix II, section 3). LLVM's sdiv and srem truncate toward zero instead, so their results
// are corrected whenever srem's remainder is negative.

fn euclidean_div<'ctx>(
    context: &CodeGenContext<'ctx>,
    dividend: IntValue<'ctx>,
    divisor: IntValue<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let int_type = context.context.i64_type();
    trap_if_zero(context, divisor, "div")?;
    // int_min div -1 is the one quotient that doesn't fit. LLVM leaves sdiv and srem undefined
    // for it, so the check must come before them.
    let is_min = builder.build_int_compare(
        IntPredicate::EQ,
        dividend,
        int_type.const_int(i64::MIN as u64, true),
        "div.is_min",
    )?;
    let is_minus_one = builder.build_int_compare(
        IntPredicate::EQ,
        divisor,
        int_type.const_all_ones(),
        "div.by_minus_one",
    )?;
    let overflows = builder.build_and(is_min, is_minus_one, "div.overflows")?;
    trap_if(context, overflows, "div.overflow")?;

    let quotient = builder.build_int_signed_div(dividend, divisor, "div.sdiv")?;
    let remainder = builder.build_int_signed_rem(dividend, divisor, "div.srem")?;
    // A negative remainder means truncation stopped one step short of the Euclidean quotient,
    // which is one more step against the divisor's sign: -7 div 2 is -4, and -7 div -2 is 4.
    let needs_step = is_negative(context, remainder, "div.needs_step")?;
    let step = builder
        .build_select(
            is_negative(context, divisor, "div.divisor_is_negative")?,
            int_type.const_int(1, false),
            int_type.const_all_ones(),
            "div.step",
        )?
        .into_int_value();
    let adjusted = builder.build_int_add(quotient, step, "div.adjusted")?;
    Ok(builder
        .build_select(needs_step, adjusted, quotient, "div")?
        .into_int_value())
}

/// The remainder always fits, so `mod` never signals `overflow`, although the manual lists it.
fn euclidean_mod<'ctx>(
    context: &CodeGenContext<'ctx>,
    dividend: IntValue<'ctx>,
    divisor: IntValue<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let int_type = context.context.i64_type();
    trap_if_zero(context, divisor, "mod")?;
    // srem is undefined for int_min and -1. Dividing by 1 leaves the same remainder, zero.
    let is_minus_one = builder.build_int_compare(
        IntPredicate::EQ,
        divisor,
        int_type.const_all_ones(),
        "mod.by_minus_one",
    )?;
    let divisor = builder
        .build_select(
            is_minus_one,
            int_type.const_int(1, false),
            divisor,
            "mod.divisor",
        )?
        .into_int_value();

    let remainder = builder.build_int_signed_rem(dividend, divisor, "mod.srem")?;
    // Adding |divisor| brings a negative remainder into range. |int_min| wraps, but the sum
    // fits, so the wrapping arithmetic still gives the exact result.
    let plus = builder.build_int_add(remainder, divisor, "mod.plus")?;
    let minus = builder.build_int_sub(remainder, divisor, "mod.minus")?;
    let adjusted = builder
        .build_select(
            is_negative(context, divisor, "mod.divisor_is_negative")?,
            minus,
            plus,
            "mod.adjusted",
        )?
        .into_int_value();
    Ok(builder
        .build_select(
            is_negative(context, remainder, "mod.srem_is_negative")?,
            adjusted,
            remainder,
            "mod",
        )?
        .into_int_value())
}

fn trap_if_zero<'ctx>(
    context: &CodeGenContext<'ctx>,
    divisor: IntValue<'ctx>,
    name: &str,
) -> Result<(), CodeGenError> {
    let is_zero = context.builder.build_int_compare(
        IntPredicate::EQ,
        divisor,
        zero(context),
        &format!("{name}.is_zero"),
    )?;
    trap_if(context, is_zero, &format!("{name}.zero_divide"))
}

fn is_negative<'ctx>(
    context: &CodeGenContext<'ctx>,
    val: IntValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    compare(context, IntPredicate::SLT, val, zero(context), name)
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
    let (result, overflowed) = with_overflow(context, intrinsic, lhs, rhs, name)?;
    trap_if(context, overflowed, &format!("{name}.overflow"))?;
    Ok(result)
}

/// Apply one of LLVM's `*.with.overflow` intrinsics, returning the wrapped result and whether it
/// overflowed.
pub(super) fn with_overflow<'ctx>(
    context: &CodeGenContext<'ctx>,
    intrinsic: &str,
    lhs: IntValue<'ctx>,
    rhs: IntValue<'ctx>,
    name: &str,
) -> Result<(IntValue<'ctx>, IntValue<'ctx>), CodeGenError> {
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
    Ok((result, overflowed))
}

/// Abort the program if `condition` is true, and continue in a new block otherwise.
pub(super) fn trap_if<'ctx>(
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
