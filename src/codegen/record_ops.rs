//! Code generation for the record and struct operations on whole objects (Appendix II.9, II.10).
//!
//! `record$equal` is inline. Every other one is a private helper function, emitted the first
//! time the module uses it for a type, because what it does depends on the type's fields. A
//! helper follows the routine convention, so its callers handle `failure` like any other call.

use inkwell::module::Linkage;
use inkwell::types::BasicTypeEnum;
use inkwell::values::{AnyValue, AnyValueEnum, BasicValueEnum, FunctionValue, PointerValue};
use inkwell::IntPredicate;

use super::error::CodeGenError;
use super::outcome::{call_routine, caller_buffer, load_slot, return_status, routine_type};
use super::outcome::{store_slot, NORMAL};
use super::record::{allocate, store_field};
use super::typespec::LLVMTypes;
use super::{to_call_arg, CodeGenContext};
use crate::semantic::builtins::{HelperOp, ResolvedOp};
use crate::semantic::sem_tree::{Fields, TypeSpec};

/// `record$equal`: whether both arguments are the same record.
pub(super) fn emit_identity<'ctx>(
    op: &ResolvedOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let [left, right] = args else {
        return Err(CodeGenError::BuildFailed(format!(
            "{op} takes 2 arguments, but was given {}",
            args.len()
        )));
    };
    let left = pointer_arg(op, *left)?;
    let right = pointer_arg(op, *right)?;
    Ok(context
        .builder
        .build_int_compare(IntPredicate::EQ, left, right, "same")?
        .as_any_value_enum())
}

/// Call the helper function for `op`, emitting it first if the module doesn't have it yet.
pub(super) fn emit_helper_call<'ctx>(
    op: &ResolvedOp,
    helper: HelperOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let [result_type] = op.returns() else {
        return Err(CodeGenError::BuildFailed(format!(
            "{op} must return a single value"
        )));
    };
    for (arg, typ) in args.iter().zip(op.args()) {
        let basic = BasicValueEnum::try_from(*arg).map_err(|_| {
            CodeGenError::BuildFailed(format!("{op} argument is not a basic LLVM value"))
        })?;
        if basic.get_type() != typ.to_basic_type(context) {
            return Err(CodeGenError::BuildFailed(format!(
                "{op} argument has LLVM type {:?}, expected {typ}",
                basic.get_type()
            )));
        }
    }
    let function = helper_function(op, helper, context)?;
    let call_args = args
        .iter()
        .map(|&arg| to_call_arg(arg))
        .collect::<Result<Vec<_>, _>>()?;
    let buffer = call_routine(function, &call_args, context)?;
    Ok(load_slot(buffer, 0, result_type, "result", context)?.as_any_value_enum())
}

fn helper_function<'ctx>(
    op: &ResolvedOp,
    helper: HelperOp,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    if let Some(function) = context.helper(op) {
        return Ok(function);
    }
    let params: Vec<BasicTypeEnum> = op
        .args()
        .iter()
        .map(|typ| typ.to_basic_type(context))
        .collect();
    // The uppercase prefix and the dot keep the name apart from every proc, runtime function and
    // own variable, and private linkage keeps it apart from other modules' helpers.
    let name = context.get_name(&format!("CLU_helper_{}", op.to_string().replace('$', "_")));
    let function = context.module.add_function(
        &name,
        routine_type(&params, context),
        Some(Linkage::Private),
    );
    for (param, name) in function.get_param_iter().zip(["out", "arg1", "arg2"]) {
        param.set_name(name);
    }
    context.emit_helper(op, function, || {
        emit_helper_body(op, helper, function, context)
    })?;
    Ok(function)
}

fn emit_helper_body<'ctx>(
    op: &ResolvedOp,
    helper: HelperOp,
    function: FunctionValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let [result_type] = op.returns() else {
        return Err(CodeGenError::BuildFailed(format!(
            "{op} must return a single value"
        )));
    };
    // Parameter 0 is the outcome buffer.
    let params: Vec<BasicValueEnum> = function.get_param_iter().skip(1).collect();
    let result: BasicValueEnum = match (helper, params.as_slice()) {
        (HelperOp::ShallowCopy, &[object]) => {
            shallow_copy(pointer_arg(op, object.into())?, result_type, context)?.into()
        }
        (HelperOp::Replace, &[object, value]) => {
            let index = op.selector().ok_or_else(|| {
                CodeGenError::BuildFailed(format!("{op} is missing its field selector"))
            })?;
            let field = fields_of(op.owner())?
                .as_slice()
                .get(index)
                .ok_or_else(|| {
                    CodeGenError::BuildFailed(format!("{op} field index {index} out of bounds"))
                })?;
            let index = u32::try_from(index).map_err(|_| {
                CodeGenError::BuildFailed("too many record or struct fields".to_owned())
            })?;
            let copy = shallow_copy(pointer_arg(op, object.into())?, op.owner(), context)?;
            store_field(copy, index, value, &field.typ, context)?;
            copy.into()
        }
        (HelperOp::Compare(_) | HelperOp::Copy, _) => return Err(CodeGenError::Unimplemented),
        (HelperOp::ShallowCopy | HelperOp::Replace, _) => {
            return Err(CodeGenError::BuildFailed(format!(
                "{op} has the wrong number of arguments"
            )));
        }
    };
    store_slot(caller_buffer(context)?, 0, result, result_type, context)?;
    return_status(NORMAL, context)
}

/// A new object of type `typ` holding the same slots as `object`, which has the same fields.
fn shallow_copy<'ctx>(
    object: PointerValue<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    let size = u64::try_from(fields_of(typ)?.as_slice().len())
        .ok()
        .and_then(|count| count.checked_mul(8))
        .ok_or_else(|| CodeGenError::BuildFailed("too many record or struct fields".to_owned()))?;
    let copy = allocate(typ, context)?;
    let size = context.context.i64_type().const_int(size, false);
    context.builder.build_memcpy(copy, 8, object, 8, size)?;
    Ok(copy)
}

fn fields_of(typ: &TypeSpec) -> Result<&Fields, CodeGenError> {
    match typ {
        TypeSpec::Record(fields) | TypeSpec::Struct(fields) => Ok(fields),
        _ => Err(CodeGenError::BuildFailed(format!(
            "{typ} is not a record or struct"
        ))),
    }
}

fn pointer_arg<'ctx>(
    op: &ResolvedOp,
    arg: AnyValueEnum<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    match arg {
        AnyValueEnum::PointerValue(pointer) => Ok(pointer),
        _ => Err(CodeGenError::BuildFailed(format!(
            "{op} argument did not produce a pointer value"
        ))),
    }
}
