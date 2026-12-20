//! Conversion to `any` (see "Type inclusion and `any`" in `cluck_internals/type-parameters.md`).
//!
//! An `any` is a pointer to a box in libcluck that holds the object as a word, along with the
//! descriptor of its type. Making the box allocates, so every conversion can signal `failure`.

use inkwell::values::{AnyValue, BasicValueEnum};
use inkwell::AddressSpace;

use super::builtin::encode_word;
use super::error::CodeGenError;
use super::instance::type_descriptor;
use super::outcome::{call_routine, load_slot, routine_type};
use super::statement::evaluate;
use super::CodeGenContext;
use crate::semantic::sem_tree::{Expression, TypeSpec, TypedExpression};

/// Whether a value of type `from` can be assigned to a variable of type `to` (CLU §9.1).
pub(super) fn includes(to: &TypeSpec, from: &TypeSpec) -> bool {
    *to == TypeSpec::Any || to == from
}

/// Convert a value of type `from` to the type `to` of the variable it's assigned to.
pub(super) fn convert<'ctx>(
    value: BasicValueEnum<'ctx>,
    from: &TypeSpec,
    to: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
    if !includes(to, from) {
        return Err(CodeGenError::BuildFailed(format!(
            "{from} value assigned to {to}"
        )));
    }
    if from == to {
        return Ok(value);
    }
    let word = encode_word(value.as_any_value_enum(), from, context)?.into_int_value();
    let descriptor = type_descriptor(from, context)?;
    let ptr = context.context.ptr_type(AddressSpace::default());
    let word_type = context.context.i64_type();
    let function = context.runtime_function(
        "CLU_RT_box_any",
        routine_type(&[ptr.into(), word_type.into()], context),
    )?;
    let out = call_routine(function, &[descriptor.into(), word.into()], &[], context)?;
    load_slot(out, 0, &TypeSpec::Any, "any", context)
}

/// Convert each value to the type of the variable it's assigned to, from left to right. The
/// caller stores them only after this, so a failure leaves every variable unchanged.
pub(super) fn convert_all<'ctx, 'a>(
    values: Vec<BasicValueEnum<'ctx>>,
    from: &[TypeSpec],
    to: impl IntoIterator<Item = &'a TypeSpec>,
    context: &CodeGenContext<'ctx>,
) -> Result<Vec<BasicValueEnum<'ctx>>, CodeGenError> {
    values
        .into_iter()
        .zip(from)
        .zip(to)
        .map(|((value, from), to)| convert(value, from, to, context))
        .collect()
}

/// Evaluate every expression from left to right, and only then make the conversions to `any`.
/// An exception that a later expression raises comes before running out of memory for an earlier
/// one's box.
pub(super) fn evaluate_all<'ctx>(
    exps: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<Vec<BasicValueEnum<'ctx>>, CodeGenError> {
    let values = exps
        .iter()
        .map(|exp| evaluate(unconverted(exp), context))
        .collect::<Result<Vec<_>, _>>()?;
    exps.iter()
        .zip(values)
        .map(|(exp, value)| finish_conversion(exp, value, context))
        .collect()
}

/// The part of `exp` to evaluate before any conversion: what is left of it without the
/// conversions to `any` at its top. `Up` only changes a value's type, so conversions under it wait
/// too. That is how a `cvt` result converts when the cluster's rep is `any`.
pub(super) fn unconverted(exp: &TypedExpression) -> &TypedExpression {
    match &exp.exp {
        Expression::ToAny(value) | Expression::Up(value) => unconverted(value),
        _ => exp,
    }
}

/// Make the conversions that `unconverted` left out, given the value of `unconverted(exp)`.
pub(super) fn finish_conversion<'ctx>(
    exp: &TypedExpression,
    value: BasicValueEnum<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
    match &exp.exp {
        Expression::ToAny(operand) => {
            let value = finish_conversion(operand, value, context)?;
            convert(value, &operand.typ, &TypeSpec::Any, context)
        }
        Expression::Up(rep) => {
            let value = finish_conversion(rep, value, context)?;
            up(value, &rep.typ, &exp.typ, context)
        }
        _ => Ok(value),
    }
}

/// View `value`, of a cluster's rep type `rep`, as the cluster's type `typ`.
fn up<'ctx>(
    value: BasicValueEnum<'ctx>,
    rep: &TypeSpec,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
    if !matches!(typ, TypeSpec::Cluster(_)) {
        return Err(CodeGenError::BuildFailed(format!(
            "up to {typ}, which is not a cluster type"
        )));
    }
    let word = encode_word(value.as_any_value_enum(), rep, context)?;
    Ok(word.into_int_value().into())
}
