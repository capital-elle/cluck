//! Inline code for the `real` operations (Appendix II, section 4).
//!
//! Signals aren't implemented yet, so an operation that would signal aborts the program with
//! `llvm.trap` instead. Results are checked after IEEE 754 rounding, as constant evaluation
//! checks them: an infinite result overflowed, and a zero or subnormal one underflowed unless the
//! exact result is zero. Real is the normal doubles, so `Real_Min` is the least normal double.

use inkwell::values::{AnyValue, AnyValueEnum, FloatValue, IntValue};
use inkwell::FloatPredicate;

use super::error::CodeGenError;
use super::inkwell_utils::intrinsic_function;
use super::int_ops::trap_if;
use super::CodeGenContext;
use crate::semantic::builtins::RealOp;

pub fn emit_real_op<'ctx>(
    op: RealOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let real = |i: usize| args[i].into_float_value();
    let result = match op {
        RealOp::Add => {
            let sum = builder.build_float_add(real(0), real(1), "add")?;
            // A sum that rounds to zero is exactly zero.
            let nonzero = is_nonzero(context, sum, "add.nonzero")?;
            check_range(context, sum, nonzero, "add")?.as_any_value_enum()
        }
        RealOp::Sub => {
            let difference = builder.build_float_sub(real(0), real(1), "sub")?;
            let nonzero = is_nonzero(context, difference, "sub.nonzero")?;
            check_range(context, difference, nonzero, "sub")?.as_any_value_enum()
        }
        RealOp::Mul => {
            let nonzero = builder.build_and(
                is_nonzero(context, real(0), "mul.lhs_nonzero")?,
                is_nonzero(context, real(1), "mul.rhs_nonzero")?,
                "mul.nonzero",
            )?;
            let product = builder.build_float_mul(real(0), real(1), "mul")?;
            check_range(context, product, nonzero, "mul")?.as_any_value_enum()
        }
        RealOp::Minus => builder
            .build_float_neg(real(0), "minus")?
            .as_any_value_enum(),
        RealOp::Div => div(context, real(0), real(1))?.as_any_value_enum(),
        RealOp::Power => power(context, real(0), real(1))?.as_any_value_enum(),
        RealOp::I2r => {
            // Every int is within Real_Max, so i2r never signals overflow.
            builder
                .build_signed_int_to_float(
                    args[0].into_int_value(),
                    context.context.f64_type(),
                    "i2r",
                )?
                .as_any_value_enum()
        }
        RealOp::R2i => r2i(context, real(0))?.as_any_value_enum(),
        RealOp::Trunc => {
            let truncated = unary_intrinsic(context, "llvm.trunc", real(0), "trunc.integral")?;
            to_int(context, truncated, "trunc")?.as_any_value_enum()
        }
        RealOp::Lt => compare(context, FloatPredicate::OLT, real(0), real(1), "lt")?,
        RealOp::Le => compare(context, FloatPredicate::OLE, real(0), real(1), "le")?,
        RealOp::Ge => compare(context, FloatPredicate::OGE, real(0), real(1), "ge")?,
        RealOp::Gt => compare(context, FloatPredicate::OGT, real(0), real(1), "gt")?,
        RealOp::Equal => compare(context, FloatPredicate::OEQ, real(0), real(1), "equal")?,
        RealOp::Copy => args[0],
    };
    Ok(result)
}

fn div<'ctx>(
    context: &CodeGenContext<'ctx>,
    dividend: FloatValue<'ctx>,
    divisor: FloatValue<'ctx>,
) -> Result<FloatValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let by_zero = builder.build_float_compare(
        FloatPredicate::OEQ,
        divisor,
        real_const(context, 0.0),
        "div.by_zero",
    )?;
    trap_if(context, by_zero, "div.zero_divide")?;
    let nonzero = is_nonzero(context, dividend, "div.nonzero")?;
    let quotient = builder.build_float_div(dividend, divisor, "div")?;
    check_range(context, quotient, nonzero, "div")
}

/// `power` with LLVM's `pow` intrinsic, which lowers to a call to the C library's `pow`.
fn power<'ctx>(
    context: &CodeGenContext<'ctx>,
    base: FloatValue<'ctx>,
    exponent: FloatValue<'ctx>,
) -> Result<FloatValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let zero = real_const(context, 0.0);
    let pow = intrinsic_function(context, "llvm.pow", &[context.context.f64_type().into()])?;

    let base_is_zero =
        builder.build_float_compare(FloatPredicate::OEQ, base, zero, "pow.base_zero")?;
    let exponent_is_negative = builder.build_float_compare(
        FloatPredicate::OLT,
        exponent,
        zero,
        "pow.exponent_negative",
    )?;
    let zero_divide =
        builder.build_and(base_is_zero, exponent_is_negative, "pow.divides_by_zero")?;
    trap_if(context, zero_divide, "pow.zero_divide")?;

    let base_is_negative =
        builder.build_float_compare(FloatPredicate::OLT, base, zero, "pow.base_negative")?;
    let integral = unary_intrinsic(context, "llvm.trunc", exponent, "pow.exponent_integral")?;
    let fractional = builder.build_float_compare(
        FloatPredicate::ONE,
        exponent,
        integral,
        "pow.exponent_fractional",
    )?;
    let complex = builder.build_and(base_is_negative, fractional, "pow.complex")?;
    trap_if(context, complex, "pow.complex_result")?;

    // Only a zero base gives an exactly zero power.
    let nonzero = is_nonzero(context, base, "pow.nonzero")?;
    let result = builder
        .build_call(pow, &[base.into(), exponent.into()], "pow")?
        .as_any_value_enum()
        .into_float_value();
    check_range(context, result, nonzero, "pow")
}

/// `r2i` rounds to the nearest int, and toward zero when its argument is halfway between two.
fn r2i<'ctx>(
    context: &CodeGenContext<'ctx>,
    val: FloatValue<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let copysign = intrinsic_function(
        context,
        "llvm.copysign",
        &[context.context.f64_type().into()],
    )?;
    let truncated = unary_intrinsic(context, "llvm.trunc", val, "r2i.truncated")?;
    // Subtracting the integer part is exact, so this compares the true fraction. A fraction
    // only exists below 2^52, where adding one is exact too.
    let fraction = builder.build_float_sub(val, truncated, "r2i.fraction")?;
    let distance = unary_intrinsic(context, "llvm.fabs", fraction, "r2i.distance")?;
    let rounds_away = builder.build_float_compare(
        FloatPredicate::OGT,
        distance,
        real_const(context, 0.5),
        "r2i.rounds_away",
    )?;
    let step = builder
        .build_call(
            copysign,
            &[real_const(context, 1.0).into(), val.into()],
            "r2i.step",
        )?
        .as_any_value_enum()
        .into_float_value();
    let away = builder.build_float_add(truncated, step, "r2i.away")?;
    let rounded = builder
        .build_select(rounds_away, away, truncated, "r2i.rounded")?
        .into_float_value();
    to_int(context, rounded, "r2i")
}

/// Convert an integral real to an int, aborting if it's outside the int range.
fn to_int<'ctx>(
    context: &CodeGenContext<'ctx>,
    integral: FloatValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    // -2^63 is the least int, and 2^63 is one more than the greatest. Both are exact reals.
    // LLVM's fptosi gives poison outside the range, so the check must come first.
    let least = i64::MIN as f64;
    let in_range = builder.build_and(
        builder.build_float_compare(
            FloatPredicate::OGE,
            integral,
            real_const(context, least),
            &format!("{name}.above_least"),
        )?,
        builder.build_float_compare(
            FloatPredicate::OLT,
            integral,
            real_const(context, -least),
            &format!("{name}.below_limit"),
        )?,
        &format!("{name}.in_range"),
    )?;
    let out_of_range = builder.build_not(in_range, &format!("{name}.out_of_range"))?;
    trap_if(context, out_of_range, &format!("{name}.overflow"))?;
    Ok(builder.build_float_to_signed_int(integral, context.context.i64_type(), name)?)
}

/// Abort if `result` overflowed, or if it underflowed when the exact result is `nonzero`.
fn check_range<'ctx>(
    context: &CodeGenContext<'ctx>,
    result: FloatValue<'ctx>,
    nonzero: IntValue<'ctx>,
    name: &str,
) -> Result<FloatValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let magnitude = unary_intrinsic(context, "llvm.fabs", result, &format!("{name}.magnitude"))?;
    let overflowed = builder.build_float_compare(
        FloatPredicate::OEQ,
        magnitude,
        real_const(context, f64::INFINITY),
        &format!("{name}.is_infinite"),
    )?;
    trap_if(context, overflowed, &format!("{name}.overflow"))?;
    let tiny = builder.build_float_compare(
        FloatPredicate::OLT,
        magnitude,
        real_const(context, f64::MIN_POSITIVE),
        &format!("{name}.is_tiny"),
    )?;
    let underflowed = builder.build_and(tiny, nonzero, &format!("{name}.underflowed"))?;
    trap_if(context, underflowed, &format!("{name}.underflow"))?;
    Ok(result)
}

fn is_nonzero<'ctx>(
    context: &CodeGenContext<'ctx>,
    val: FloatValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    Ok(context.builder.build_float_compare(
        FloatPredicate::ONE,
        val,
        real_const(context, 0.0),
        name,
    )?)
}

fn compare<'ctx>(
    context: &CodeGenContext<'ctx>,
    predicate: FloatPredicate,
    lhs: FloatValue<'ctx>,
    rhs: FloatValue<'ctx>,
    name: &str,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    Ok(context
        .builder
        .build_float_compare(predicate, lhs, rhs, name)?
        .as_any_value_enum())
}

fn unary_intrinsic<'ctx>(
    context: &CodeGenContext<'ctx>,
    intrinsic: &str,
    val: FloatValue<'ctx>,
    name: &str,
) -> Result<FloatValue<'ctx>, CodeGenError> {
    let function = intrinsic_function(context, intrinsic, &[context.context.f64_type().into()])?;
    Ok(context
        .builder
        .build_call(function, &[val.into()], name)?
        .as_any_value_enum()
        .into_float_value())
}

fn real_const<'ctx>(context: &CodeGenContext<'ctx>, value: f64) -> FloatValue<'ctx> {
    context.context.f64_type().const_float(value)
}
