//! Private helpers for records, structs and tagged unions (Appendix II.9–II.12).
//! Each helper is emitted on first use and follows the routine convention so callers
//! handle `failure` like any other call.

use std::collections::HashSet;

use inkwell::types::BasicTypeEnum;
use inkwell::values::{AnyValue, AnyValueEnum, BasicValueEnum, FunctionValue, PointerValue};
use inkwell::IntPredicate;

use super::builtin::emit_builtin;
use super::error::CodeGenError;
use super::outcome::{call_routine, caller_buffer, load_slot, return_status, routine_type};
use super::outcome::{store_slot, NORMAL};
use super::record::{allocate, load_field, store_field};
use super::typespec::LLVMTypes;
use super::{to_call_arg, CodeGenContext};
use crate::semantic::builtins::{lookup, HelperOp, Implementation, ResolvedOp};
use crate::semantic::sem_tree::{Fields, TypeSpec};

/// Address identity for records, variants and procedures.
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
    // Only the caller has the instance that tells us how wide a field of type t is.
    if let (
        Implementation::Helper(HelperOp::Replace),
        [_, TypeSpec::Parameter(_)],
        [object, AnyValueEnum::IntValue(value)],
    ) = (op.op().implementation, op.args(), args)
    {
        let copy = replace_field(op, pointer_arg(op, *object)?, (*value).into(), context)?;
        return Ok(copy.as_any_value_enum());
    }
    let function = helper_function(op, context)?;
    let call_args = args
        .iter()
        .map(|&arg| to_call_arg(arg))
        .collect::<Result<Vec<_>, _>>()?;
    let buffer = call_routine(function, &call_args, &[], context)?;
    Ok(load_slot(buffer, 0, result_type, "result", context)?.as_any_value_enum())
}

/// Identifies a helper by its operation, the owner's field list and the selector. Types are
/// shared `Arc`s, so this is cheap where comparing whole types would walk deeply nested ones.
/// The cache keeps the `ResolvedOp`, so no field list in a key can be freed and reused.
pub(super) type HelperKey = (usize, usize, Option<usize>);

pub(super) fn helper_key(op: &ResolvedOp) -> HelperKey {
    let fields = op
        .owner()
        .fields()
        .map_or(std::ptr::null(), std::sync::Arc::as_ptr);
    (
        std::ptr::from_ref(op.op()) as usize,
        fields as usize,
        op.selector(),
    )
}

/// The helper function for `op`, emitting it first if the module doesn't have it yet.
///
/// The helpers it calls for its components are emitted before it, innermost first, so emitting
/// one helper never recurses into emitting another, however deeply the types nest.
fn helper_function<'ctx>(
    op: &ResolvedOp,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    if let Some(function) = context.helper(op) {
        return Ok(function);
    }
    for pending in helpers_innermost_first(op, context) {
        emit_new_helper(&pending, context)?;
    }
    context
        .helper(op)
        .ok_or_else(|| CodeGenError::BuildFailed(format!("{op} helper was not emitted")))
}

/// `op` and the helpers it needs that the module doesn't have yet, each after the ones it calls.
fn helpers_innermost_first(op: &ResolvedOp, context: &CodeGenContext<'_>) -> Vec<ResolvedOp> {
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![(op.clone(), false)];
    while let Some((op, expanded)) = stack.pop() {
        if expanded {
            order.push(op);
            continue;
        }
        // Types can't be recursive, so an operation seen before has already been ordered.
        if context.helper(&op).is_some() || !seen.insert(helper_key(&op)) {
            continue;
        }
        let components = component_helpers(&op);
        stack.push((op, true));
        stack.extend(components.into_iter().map(|component| (component, false)));
    }
    order
}

/// The helper operations that `op`'s helper calls directly on its components.
fn component_helpers(op: &ResolvedOp) -> Vec<ResolvedOp> {
    let Implementation::Helper(helper) = op.op().implementation else {
        return Vec::new();
    };
    let (Some(name), Some(fields)) = (helper.component_op(), op.owner().fields()) else {
        return Vec::new();
    };
    fields
        .iter()
        .filter_map(|field| lookup(&field.typ, name))
        .filter(|component| matches!(component.op().implementation, Implementation::Helper(_)))
        .collect()
}

fn emit_new_helper<'ctx>(
    op: &ResolvedOp,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let Implementation::Helper(helper) = op.op().implementation else {
        return Err(CodeGenError::BuildFailed(format!("{op} is not a helper")));
    };
    let params: Vec<BasicTypeEnum> = op
        .args()
        .iter()
        .map(|typ| typ.to_basic_type(context))
        .collect();
    // The uppercase prefix and the dot keep the name apart from every proc, runtime function and
    // own variable, and private linkage keeps it apart from other modules' helpers.
    let name = context.get_name(&format!("CLU_helper_{}", op.to_string().replace('$', "_")));
    context.emit_helper(op, &name, routine_type(&params, context), |function| {
        for (param, name) in function.get_param_iter().zip(["out", "arg1", "arg2"]) {
            param.set_name(name);
        }
        emit_helper_body(op, helper, function, context)
    })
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
    if let TypeSpec::Oneof(tags) | TypeSpec::Variant(tags) = op.owner() {
        return super::tagged_union::emit_helper(
            op,
            helper,
            tags,
            &params,
            result_type,
            function,
            context,
        );
    }
    match (helper, params.as_slice()) {
        (HelperOp::ShallowCopy, &[object]) => {
            let copy = shallow_copy(pointer_arg(op, object.into())?, result_type, context)?;
            return_helper_value(copy.into(), result_type, context)
        }
        (HelperOp::Replace, &[object, value]) => {
            let copy = replace_field(op, pointer_arg(op, object.into())?, value, context)?;
            return_helper_value(copy.into(), result_type, context)
        }
        (HelperOp::Compare(name), &[left, right]) => {
            emit_compare(op, name, left, right, result_type, function, context)
        }
        (HelperOp::Copy, &[object]) => emit_copy(op, object, result_type, context),
        _ => Err(CodeGenError::BuildFailed(format!(
            "{op} has the wrong number of arguments"
        ))),
    }
}

fn emit_compare<'ctx>(
    op: &ResolvedOp,
    component_op_name: &str,
    left: BasicValueEnum<'ctx>,
    right: BasicValueEnum<'ctx>,
    result_type: &TypeSpec,
    function: FunctionValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    if *result_type != TypeSpec::Bool {
        return Err(CodeGenError::BuildFailed(format!(
            "{op} must return bool, found {result_type}"
        )));
    }
    let left = pointer_arg(op, left.into())?;
    let right = pointer_arg(op, right.into())?;
    let fields = fields_of(op.owner())?;
    let bool_type = context.context.bool_type();
    let false_block = context.context.append_basic_block(function, "false");
    for (index, field) in fields.as_slice().iter().enumerate() {
        let comp_op = lookup(&field.typ, component_op_name).ok_or_else(|| {
            CodeGenError::BuildFailed(format!(
                "{} has no {component_op_name} operation",
                field.typ
            ))
        })?;
        if comp_op.returns() != [TypeSpec::Bool] {
            return Err(CodeGenError::BuildFailed(format!(
                "{comp_op} must return a single bool"
            )));
        }
        let index = u32::try_from(index).map_err(|_| {
            CodeGenError::BuildFailed("too many record or struct fields".to_owned())
        })?;
        let left_val = load_field(left, index, &field.typ, &field.name, context)?;
        let right_val = load_field(right, index, &field.typ, &field.name, context)?;
        let equal = emit_builtin(&comp_op, &[left_val.into(), right_val.into()], context)?;
        let AnyValueEnum::IntValue(equal) = equal else {
            return Err(CodeGenError::BuildFailed(format!(
                "{comp_op} did not produce a bool value"
            )));
        };
        if equal.get_type() != bool_type {
            return Err(CodeGenError::BuildFailed(format!(
                "{comp_op} produced LLVM type {:?}, expected i1",
                equal.get_type()
            )));
        }
        let next_block = context.context.append_basic_block(function, "next");
        context
            .builder
            .build_conditional_branch(equal, next_block, false_block)?;
        context.builder.position_at_end(next_block);
    }
    return_helper_value(bool_type.const_int(1, false).into(), result_type, context)?;

    // Keep the short-circuit false block at the end of the function after any component calls.
    if let Some(last_bb) = function.get_last_basic_block() {
        if last_bb != false_block {
            false_block.move_after(last_bb).map_err(|()| {
                CodeGenError::BuildFailed("failed to reorder false block".to_owned())
            })?;
        }
    }
    context.builder.position_at_end(false_block);
    return_helper_value(bool_type.const_zero().into(), result_type, context)
}

fn emit_copy<'ctx>(
    op: &ResolvedOp,
    object: BasicValueEnum<'ctx>,
    result_type: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    if result_type != op.owner() {
        return Err(CodeGenError::BuildFailed(format!(
            "{op} must return {}, found {result_type}",
            op.owner()
        )));
    }
    let object = pointer_arg(op, object.into())?;
    let fields = fields_of(op.owner())?;
    let copy = allocate(op.owner(), context)?;
    for (index, field) in fields.as_slice().iter().enumerate() {
        let copy_op = lookup(&field.typ, "copy").ok_or_else(|| {
            CodeGenError::BuildFailed(format!("{} has no copy operation", field.typ))
        })?;
        if copy_op.returns() != std::slice::from_ref(&field.typ) {
            return Err(CodeGenError::BuildFailed(format!(
                "{copy_op} must return a single {}",
                field.typ
            )));
        }
        let index = u32::try_from(index).map_err(|_| {
            CodeGenError::BuildFailed("too many record or struct fields".to_owned())
        })?;
        let value = load_field(object, index, &field.typ, &field.name, context)?;
        let copied = emit_builtin(&copy_op, &[value.into()], context)?;
        let copied = BasicValueEnum::try_from(copied).map_err(|_| {
            CodeGenError::BuildFailed(format!("{copy_op} did not produce a basic LLVM value"))
        })?;
        store_field(copy, index, copied, &field.typ, context)?;
    }
    return_helper_value(copy.into(), result_type, context)
}

pub(super) fn return_helper_value<'ctx>(
    result: BasicValueEnum<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    store_slot(caller_buffer(context)?, 0, result, typ, context)?;
    return_status(NORMAL, context)
}

fn replace_field<'ctx>(
    op: &ResolvedOp,
    object: PointerValue<'ctx>,
    value: BasicValueEnum<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    let index = op
        .selector()
        .ok_or_else(|| CodeGenError::BuildFailed(format!("{op} is missing its field selector")))?;
    let field = fields_of(op.owner())?
        .as_slice()
        .get(index)
        .ok_or_else(|| {
            CodeGenError::BuildFailed(format!("{op} field index {index} out of bounds"))
        })?;
    let index = u32::try_from(index)
        .map_err(|_| CodeGenError::BuildFailed("too many record or struct fields".to_owned()))?;
    let copy = shallow_copy(object, op.owner(), context)?;
    store_field(copy, index, value, &field.typ, context)?;
    Ok(copy)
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

pub(super) fn pointer_arg<'ctx>(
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

#[cfg(test)]
mod tests {
    use inkwell::context::Context;

    use super::*;
    use crate::codegen::{CodeGen, HandlerBinding, HandlerFrame, HandlerTarget, LoopTargets};
    use crate::semantic::sem_tree::{ExceptionSpec, Field};
    use crate::testing::utils::{analyze_str, snapshot_codegen_context};

    #[test]
    fn failed_helper_restores_the_caller_and_can_be_retried() {
        let llvm = Context::create();
        let ctx = snapshot_codegen_context(&llvm, "test");
        let fields = Fields::new(vec![Field {
            name: "x".into(),
            typ: TypeSpec::Int,
        }])
        .unwrap();
        let op = lookup(&TypeSpec::Record(fields.into()), "copy").unwrap();
        let ty = routine_type(&[], &ctx);

        let signals = vec![ExceptionSpec {
            name: "done".into(),
            types: vec![],
        }];
        ctx.emit_nested_function("caller", ty, signals, 2, |caller| {
            let entry = ctx.current_block()?;
            let out = caller.get_first_param().unwrap().into_pointer_value();
            let scratch = ctx.outcome_buffer()?;
            ctx.add_symbol("outer", scratch, &TypeSpec::Int)?;
            ctx.function.borrow_mut().loops.push(LoopTargets {
                continue_block: entry,
                break_block: entry,
            });
            ctx.function.borrow_mut().handlers.push(HandlerFrame {
                handlers: vec![],
                others: Some(HandlerTarget {
                    binding: HandlerBinding::Ignore,
                    body_block: entry,
                }),
            });
            let result = ctx.emit_helper(&op, "failed", ty, |failed| {
                assert_eq!(ctx.current_function()?, failed);
                assert!(ctx.get_symbol("outer").is_none());
                assert!(ctx.innermost_loop().is_none());
                assert!(ctx.resolve_handler("failure").is_none());
                assert!(ctx.function.borrow().routine_signals.is_empty());
                assert_ne!(ctx.outcome_buffer()?, scratch);
                assert_eq!(
                    caller_buffer(&ctx)?,
                    failed.get_first_param().unwrap().into_pointer_value()
                );
                ctx.add_symbol("local", ctx.outcome_buffer()?, &TypeSpec::Int)?;
                Err(CodeGenError::Unimplemented)
            });
            assert_eq!(result, Err(CodeGenError::Unimplemented));
            assert!(ctx.module.get_function("failed").is_none());
            assert!(ctx.helper(&op).is_none());

            assert_eq!(ctx.current_block()?, entry);
            assert_eq!(ctx.get_symbol("outer"), Some(scratch));
            assert!(ctx.get_symbol("local").is_none());
            assert_eq!(ctx.innermost_loop().unwrap().break_block, entry);
            assert_eq!(ctx.resolve_handler("failure").unwrap().body_block, entry);
            assert_eq!(ctx.function.borrow().routine_signals[0].name, "done");
            assert_eq!(ctx.outcome_buffer()?, scratch);
            assert_eq!(caller_buffer(&ctx)?, out);

            let helper = helper_function(&op, &ctx)?;
            assert_eq!(ctx.helper(&op), Some(helper));
            assert_eq!(ctx.current_block()?, entry);
            return_status(NORMAL, &ctx)
        })
        .unwrap();
        assert!(ctx.builder.get_insert_block().is_none());
        assert!(ctx.helper(&op).is_some());
        ctx.module.verify().unwrap();
    }

    #[test]
    fn deeply_nested_types_emit_helpers_without_recursing() {
        // Emitting one helper per nesting level recursively needs several KiB of stack per
        // level, so this small stack overflows long before 200 levels unless emission iterates.
        std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(|| compile_nested(200))
            .expect("thread should start")
            .join()
            .expect("deeply nested helpers should compile");
    }

    fn compile_nested(depth: usize) {
        let mut src = "r0 = record[n: int]\ns0 = struct[n: int]\n".to_owned();
        for i in 1..=depth {
            let below = i - 1;
            src.push_str(&format!("r{i} = record[inner: r{below}, n: int]\n"));
            src.push_str(&format!("s{i} = struct[inner: s{below}, n: int]\n"));
        }
        src.push_str(&format!(
            "deep = proc(r: r{depth}, s: s{depth}) returns (bool)
                 return (r{depth}$similar(r{depth}$copy(r), r) cand s = s{depth}$copy(s))
             end deep\n"
        ));
        let (module, _) = analyze_str(&src);
        let module = module.expect("source should analyze");
        let llvm = Context::create();
        let ctx = snapshot_codegen_context(&llvm, "clu_module");
        module.codegen(&ctx).expect("source should compile");
        ctx.module.verify().expect("module should verify");
    }
}
