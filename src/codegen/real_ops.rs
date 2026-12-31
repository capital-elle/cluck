//! Inline code for the `real` operations (Appendix II, section 4).
//!
//! Results are checked as constant evaluation checks them: an infinite result overflowed, and a
//! zero or subnormal one underflowed unless the exact result is zero. A result that rounds onto
//! `Real_Max` or `Real_Min` is checked again against its operands, except for `power`. Real is the
//! normal doubles, so `Real_Min` is the least normal double.

use inkwell::values::{AnyValue, AnyValueEnum, FloatValue, IntValue};
use inkwell::{FloatPredicate, IntPredicate};

use super::CodeGenContext;
use super::error::CodeGenError;
use super::inkwell_utils::intrinsic_function;
use super::outcome::raise_if;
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
            let exact = Exact::Sum(real(0), real(1));
            check_range(context, sum, nonzero, exact, "add")?.as_any_value_enum()
        }
        RealOp::Sub => {
            let difference = builder.build_float_sub(real(0), real(1), "sub")?;
            let nonzero = is_nonzero(context, difference, "sub.nonzero")?;
            let negated = builder.build_float_neg(real(1), "sub.negated")?;
            let exact = Exact::Sum(real(0), negated);
            check_range(context, difference, nonzero, exact, "sub")?.as_any_value_enum()
        }
        RealOp::Mul => {
            let nonzero = builder.build_and(
                is_nonzero(context, real(0), "mul.lhs_nonzero")?,
                is_nonzero(context, real(1), "mul.rhs_nonzero")?,
                "mul.nonzero",
            )?;
            let product = builder.build_float_mul(real(0), real(1), "mul")?;
            let exact = Exact::Product(real(0), real(1));
            check_range(context, product, nonzero, exact, "mul")?.as_any_value_enum()
        }
        RealOp::Minus => builder
            .build_float_neg(real(0), "minus")?
            .as_any_value_enum(),
        RealOp::Abs => fabs(context, real(0), "abs")?.as_any_value_enum(),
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
    raise_if(context, by_zero, "zero_divide", "div.zero_divide")?;
    let nonzero = is_nonzero(context, dividend, "div.nonzero")?;
    let quotient = builder.build_float_div(dividend, divisor, "div")?;
    let exact = Exact::Quotient(dividend, divisor);
    check_range(context, quotient, nonzero, exact, "div")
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
    raise_if(context, zero_divide, "zero_divide", "pow.zero_divide")?;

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
    raise_if(context, complex, "complex_result", "pow.complex_result")?;

    // Only a zero base gives an exactly zero power.
    let nonzero = is_nonzero(context, base, "pow.nonzero")?;
    let result = builder
        .build_call(pow, &[base.into(), exponent.into()], "pow")?
        .as_any_value_enum()
        .into_float_value();
    check_range(context, result, nonzero, Exact::Unknown, "pow")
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

/// Convert an integral real to an int, signalling `overflow` if it's outside the int range.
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
    raise_if(
        context,
        out_of_range,
        "overflow",
        &format!("{name}.overflow"),
    )?;
    Ok(builder.build_float_to_signed_int(integral, context.context.i64_type(), name)?)
}

/// The operands of a real operation, for telling whether an exact result that rounds onto
/// `Real_Max` or `Real_Min` is outside the range.
#[derive(Clone, Copy)]
enum Exact<'ctx> {
    Sum(FloatValue<'ctx>, FloatValue<'ctx>),
    Product(FloatValue<'ctx>, FloatValue<'ctx>),
    Quotient(FloatValue<'ctx>, FloatValue<'ctx>),
    /// The C library's pow isn't exact, so its result can't place the exact power.
    Unknown,
}

/// Signal `overflow` if `result` overflowed, or `underflow` if it underflowed when the exact
/// result is `nonzero`.
fn check_range<'ctx>(
    context: &CodeGenContext<'ctx>,
    result: FloatValue<'ctx>,
    nonzero: IntValue<'ctx>,
    exact: Exact<'ctx>,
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
    raise_if(context, overflowed, "overflow", &format!("{name}.overflow"))?;
    let at_max = |outside| {
        raise_at_edge(
            context,
            magnitude,
            f64::MAX,
            outside,
            "overflow",
            name,
            "max",
        )
    };
    match exact {
        Exact::Sum(lhs, rhs) => at_max(&|| sum_beyond_max(context, lhs, rhs, name))?,
        Exact::Product(lhs, rhs) => at_max(&|| product_beyond_max(context, lhs, rhs, name))?,
        // A quotient of reals can't round down onto Real_Max from outside the range.
        Exact::Quotient(..) | Exact::Unknown => {}
    }
    let tiny = builder.build_float_compare(
        FloatPredicate::OLT,
        magnitude,
        real_const(context, f64::MIN_POSITIVE),
        &format!("{name}.is_tiny"),
    )?;
    let underflowed = builder.build_and(tiny, nonzero, &format!("{name}.underflowed"))?;
    raise_if(
        context,
        underflowed,
        "underflow",
        &format!("{name}.underflow"),
    )?;
    let at_min = |outside| {
        raise_at_edge(
            context,
            magnitude,
            f64::MIN_POSITIVE,
            outside,
            "underflow",
            name,
            "min",
        )
    };
    match exact {
        Exact::Product(lhs, rhs) => at_min(&|| product_below_min(context, lhs, rhs, name))?,
        Exact::Quotient(dividend, divisor) => {
            at_min(&|| quotient_below_min(context, dividend, divisor, name))?
        }
        // A sum of reals is a multiple of the least subnormal, so one below Real_Min is exact.
        Exact::Sum(..) | Exact::Unknown => {}
    }
    Ok(result)
}

/// If `magnitude` is `edge`, signal `signal` when `outside` says the exact result is outside the
/// range. `outside` runs only then, so other results don't pay for it.
fn raise_at_edge<'ctx>(
    context: &CodeGenContext<'ctx>,
    magnitude: FloatValue<'ctx>,
    edge: f64,
    outside: &dyn Fn() -> Result<IntValue<'ctx>, CodeGenError>,
    signal: &str,
    name: &str,
    edge_name: &str,
) -> Result<(), CodeGenError> {
    let builder = &context.builder;
    let function = context.current_function()?;
    let at_edge = builder.build_float_compare(
        FloatPredicate::OEQ,
        magnitude,
        real_const(context, edge),
        &format!("{name}.is_{edge_name}"),
    )?;
    let check_bb = context.current_block()?;
    let edge_bb = context
        .context
        .append_basic_block(function, &format!("{name}.at_{edge_name}"));
    builder.position_at_end(edge_bb);
    let past_edge = outside()?;
    raise_if(
        context,
        past_edge,
        signal,
        &format!("{name}.past_{edge_name}"),
    )?;
    let done_bb = context
        .context
        .append_basic_block(function, &format!("{name}.at_{edge_name}.done"));
    builder.build_unconditional_branch(done_bb)?;
    builder.position_at_end(check_bb);
    builder.build_conditional_branch(at_edge, edge_bb, done_bb)?;
    builder.position_at_end(done_bb);
    Ok(())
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

/// The magnitudes add only when the signs match. Then `Real_Max - hi` is exact whenever `hi` is
/// at least half of `Real_Max`, and the sum is below `Real_Max` otherwise.
fn sum_beyond_max<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: FloatValue<'ctx>,
    rhs: FloatValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let lhs_magnitude = fabs(context, lhs, &format!("{name}.lhs_magnitude"))?;
    let rhs_magnitude = fabs(context, rhs, &format!("{name}.rhs_magnitude"))?;
    let hi = binary_intrinsic(context, "llvm.maxnum", lhs_magnitude, rhs_magnitude, name)?;
    let lo = binary_intrinsic(context, "llvm.minnum", lhs_magnitude, rhs_magnitude, name)?;
    let headroom = builder.build_float_sub(
        real_const(context, f64::MAX),
        hi,
        &format!("{name}.headroom"),
    )?;
    let exceeds = builder.build_float_compare(
        FloatPredicate::OGT,
        lo,
        headroom,
        &format!("{name}.exceeds_headroom"),
    )?;
    let same_sign = builder.build_int_compare(
        IntPredicate::EQ,
        is_negative(context, lhs, &format!("{name}.lhs_negative"))?,
        is_negative(context, rhs, &format!("{name}.rhs_negative"))?,
        &format!("{name}.same_sign"),
    )?;
    Ok(builder.build_and(same_sign, exceeds, &format!("{name}.beyond_max"))?)
}

/// Each fma computes how far the exact result is inside the edge, rounding once. That's negative
/// outside the range, and rounding keeps the sign even when it rounds to -0. An exact zero is +0.
fn product_beyond_max<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: FloatValue<'ctx>,
    rhs: FloatValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let lhs_magnitude = fabs(context, lhs, &format!("{name}.lhs_magnitude"))?;
    let rhs_magnitude = fabs(context, rhs, &format!("{name}.rhs_magnitude"))?;
    let negated = context
        .builder
        .build_float_neg(lhs_magnitude, &format!("{name}.negated"))?;
    let max = real_const(context, f64::MAX);
    let max_less_exact = fma(context, negated, rhs_magnitude, max, name)?;
    is_negative(context, max_less_exact, &format!("{name}.beyond_max"))
}

/// As for `product_beyond_max`.
fn product_below_min<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: FloatValue<'ctx>,
    rhs: FloatValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let lhs_magnitude = fabs(context, lhs, &format!("{name}.lhs_magnitude"))?;
    let rhs_magnitude = fabs(context, rhs, &format!("{name}.rhs_magnitude"))?;
    let negated_min = real_const(context, -f64::MIN_POSITIVE);
    let exact_less_min = fma(context, lhs_magnitude, rhs_magnitude, negated_min, name)?;
    is_negative(context, exact_less_min, &format!("{name}.below_min"))
}

/// As for `product_beyond_max`, comparing `|dividend|` with `Real_Min * |divisor|`.
fn quotient_below_min<'ctx>(
    context: &CodeGenContext<'ctx>,
    dividend: FloatValue<'ctx>,
    divisor: FloatValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let dividend_magnitude = fabs(context, dividend, &format!("{name}.dividend_magnitude"))?;
    let divisor_magnitude = fabs(context, divisor, &format!("{name}.divisor_magnitude"))?;
    let negated_min = real_const(context, -f64::MIN_POSITIVE);
    let exact_less_min = fma(
        context,
        negated_min,
        divisor_magnitude,
        dividend_magnitude,
        name,
    )?;
    is_negative(context, exact_less_min, &format!("{name}.below_min"))
}

/// Whether the sign bit is set, which tells -0 from +0.
fn is_negative<'ctx>(
    context: &CodeGenContext<'ctx>,
    val: FloatValue<'ctx>,
    name: &str,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let builder = &context.builder;
    let i64_type = context.context.i64_type();
    let bits = builder
        .build_bit_cast(val, i64_type, &format!("{name}.bits"))?
        .into_int_value();
    Ok(builder.build_int_compare(IntPredicate::SLT, bits, i64_type.const_zero(), name)?)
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

fn fabs<'ctx>(
    context: &CodeGenContext<'ctx>,
    val: FloatValue<'ctx>,
    name: &str,
) -> Result<FloatValue<'ctx>, CodeGenError> {
    unary_intrinsic(context, "llvm.fabs", val, name)
}

fn binary_intrinsic<'ctx>(
    context: &CodeGenContext<'ctx>,
    intrinsic: &str,
    lhs: FloatValue<'ctx>,
    rhs: FloatValue<'ctx>,
    name: &str,
) -> Result<FloatValue<'ctx>, CodeGenError> {
    let function = intrinsic_function(context, intrinsic, &[context.context.f64_type().into()])?;
    let call_name = format!("{name}.{}", intrinsic.trim_start_matches("llvm."));
    Ok(context
        .builder
        .build_call(function, &[lhs.into(), rhs.into()], &call_name)?
        .as_any_value_enum()
        .into_float_value())
}

/// `a * b + c`, rounded once.
fn fma<'ctx>(
    context: &CodeGenContext<'ctx>,
    a: FloatValue<'ctx>,
    b: FloatValue<'ctx>,
    c: FloatValue<'ctx>,
    name: &str,
) -> Result<FloatValue<'ctx>, CodeGenError> {
    let function = intrinsic_function(context, "llvm.fma", &[context.context.f64_type().into()])?;
    Ok(context
        .builder
        .build_call(
            function,
            &[a.into(), b.into(), c.into()],
            &format!("{name}.fma"),
        )?
        .as_any_value_enum()
        .into_float_value())
}

fn real_const<'ctx>(context: &CodeGenContext<'ctx>, value: f64) -> FloatValue<'ctx> {
    context.context.f64_type().const_float(value)
}
