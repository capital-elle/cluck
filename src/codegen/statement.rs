//! Code generation for statements, conditional bodies, and shared statement lists.

use super::any::{convert_all, evaluate_all};
use super::builtin::{codegen_builtin_call, multi_result_call};
use super::error::CodeGenError;
use super::for_loop::Destination;
use super::outcome::{
    caller_buffer, return_status, store_slot, yield_target, FAILURE, FIRST_SIGNAL, NORMAL,
};
use super::tagged_union::{load_tag, load_value};
use super::typespec::LLVMTypes;
use super::{
    codegen_call, Assignment, CodeGen, CodeGenContext, HandlerBinding, HandlerFrame, HandlerTarget,
    LoopTargets, Symbol, WhenTarget,
};
use crate::semantic::sem_tree::{
    Body, HandlerArgs, OthersHandler, Statement, TagArm, TypeSpec, TypedExpression, WhenHandler,
};

use inkwell::basic_block::BasicBlock;
use inkwell::values::{BasicValueEnum, FunctionValue, IntValue, PointerValue};
use inkwell::AddressSpace;

/// Emits each statement in order into the current basic block.
///
/// Emission stops at the first terminating statement because an LLVM basic block may contain
/// exactly one terminator. Emitting an instruction after a `ret` would cause the function to fail
/// verification, so statements after a `return` are treated as unreachable and intentionally
/// dropped.
pub(super) fn codegen_statements<'ctx>(
    statements: &[Statement],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    for statement in statements {
        statement.codegen(context)?;
        if statement.terminates() {
            break;
        }
    }
    Ok(())
}

impl Statement {
    /// Emit the statement into the current block. A statement has no value.
    pub(super) fn codegen(&self, context: &CodeGenContext<'_>) -> Result<(), CodeGenError> {
        match self {
            Statement::Return(exps) => codegen_return(exps, context),
            Statement::Yield(exps) => codegen_yield(exps, context),
            Statement::Signal { name, values } => codegen_signal(name, values, context),
            Statement::Exit { name, values } => codegen_exit(name, values, context),
            Statement::Except {
                statement,
                handlers,
                others,
            } => codegen_except(statement, handlers, others.as_ref(), context),
            Statement::Decl { vars, typ } => {
                for name in vars {
                    declare(name, typ, context)?;
                }
                Ok(())
            }
            Statement::InitializeVariable { name, typ, exp } => {
                let var = declare(name, typ, context)?;
                var.store(evaluate(exp, context)?, context)
            }
            Statement::DeclInit { vars, assign } => {
                for (name, typ) in vars {
                    declare(name, typ, context)?;
                }
                assign.codegen(context)
            }
            Statement::Assign { name, exp } => {
                let var = context.variable(name)?;
                var.store(evaluate(exp, context)?, context)
            }
            Statement::MultiAssign { names, exps } => codegen_multi_assign(names, exps, context),
            Statement::MultiAssignInvocation {
                names,
                target,
                args,
            } => {
                let vars = lookup_vars(names, context)?;
                let values = codegen_call(target, args, Some(vars.len()), context)?;
                let results = context.proc_signature(target)?.results;
                let types = vars.iter().map(|var| &var.typ);
                let values = convert_all(values, &results, types, context)?;
                store_vars(&vars, values, context)
            }
            Statement::MultiAssignBuiltinCall { names, op, args } => {
                if names.len() != op.returns().len() {
                    return Err(CodeGenError::BuildFailed(format!(
                        "{op} returns {} results, expected {}",
                        op.returns().len(),
                        names.len()
                    )));
                }
                let vars = lookup_vars(names, context)?;
                let buffer = multi_result_call(op, args, context)?;
                let values = super::load_results(buffer, op.returns(), context)?;
                let types = vars.iter().map(|var| &var.typ);
                let values = convert_all(values, op.returns(), types, context)?;
                store_vars(&vars, values, context)
            }
            Statement::For {
                declares,
                vars,
                iterator,
                args,
                body,
            } => context.with_scope(|| {
                super::for_loop::codegen_for(*declares, vars, iterator, args, body, context)
            }),
            Statement::While { condition, body } => codegen_while(condition, body, context),
            Statement::TagCase {
                subject,
                arms,
                others,
            } => codegen_tagcase(subject, arms, others.as_ref(), context),
            Statement::If {
                condition,
                then,
                else_,
            } => codegen_if(condition, then, else_.as_ref(), context),
            Statement::Break => branch_to_loop(|targets| targets.break_block, context),
            Statement::Continue => branch_to_loop(|targets| targets.continue_block, context),
            Statement::Block(body) => {
                // A block has no control flow of its own. It only adds a scope for the names it
                // declares.
                context.with_scope(|| body.codegen(context))
            }
            Statement::Invocation { target, args } => {
                codegen_call(target, args, None, context)?;
                Ok(())
            }
            Statement::BuiltinCall { op, args } => {
                if op.returns().len() > 1 {
                    multi_result_call(op, args, context)?;
                } else {
                    codegen_builtin_call(op, args, context)?;
                }
                Ok(())
            }
        }
    }
}

impl Body {
    pub(super) fn codegen(&self, context: &CodeGenContext<'_>) -> Result<(), CodeGenError> {
        codegen_statements(&self.statements, context)
    }
}

fn codegen_return<'ctx>(
    exps: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    pass_back(exps, NORMAL, context)
}

fn codegen_yield<'ctx>(
    exps: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let values = evaluate_all(exps, context)?;
    let ptr_type = context.context.ptr_type(AddressSpace::default());
    let buf = if exps.is_empty() {
        context
            .optional_outcome_buffer()
            .unwrap_or_else(|| ptr_type.const_null())
    } else {
        let buf = context.outcome_buffer()?;
        store_slots(buf, exps, values, context)?;
        buf
    };
    let (body_fn, env) = yield_target(context)?;
    let body_fn_type = context
        .context
        .i32_type()
        .fn_type(&[ptr_type.into(), ptr_type.into()], false);
    let next = context
        .builder
        .build_indirect_call(body_fn_type, body_fn, &[env.into(), buf.into()], "next")?
        .try_as_basic_value()
        .basic()
        .ok_or_else(|| CodeGenError::BuildFailed("body function returned no status".to_owned()))?
        .into_int_value();
    let stop = context.builder.build_int_compare(
        inkwell::IntPredicate::NE,
        next,
        context.context.i32_type().const_zero(),
        "stop",
    )?;
    let function = context.current_function()?;
    let stop_bb = context.context.append_basic_block(function, "yield.stop");
    let next_bb = context.context.append_basic_block(function, "yield.next");
    context
        .builder
        .build_conditional_branch(stop, stop_bb, next_bb)?;

    context.builder.position_at_end(stop_bb);
    return_status(NORMAL, context)?;

    context.builder.position_at_end(next_bb);
    Ok(())
}

/// `signal name(values)` passes the values back like a `return` does, with the status for `name`
/// instead of the normal status.
fn codegen_signal<'ctx>(
    name: &str,
    values: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let (status, types) = if name == "failure" {
        (FAILURE, vec![TypeSpec::String])
    } else {
        let state = context.function.borrow();
        let (index, exception) = state
            .routine_signals
            .iter()
            .enumerate()
            .find(|(_, exception)| exception.name == name)
            .ok_or_else(|| CodeGenError::BuildFailed(format!("undeclared signal '{name}'")))?;
        (FIRST_SIGNAL + index as u64, exception.types.clone())
    };
    // The caller reads the declared values from its buffer, which is sized for them, so a
    // malformed tree must not store others.
    if !values.iter().map(|value| &value.typ).eq(&types) {
        return Err(CodeGenError::BuildFailed(format!(
            "signal '{name}' values don't match its declared types"
        )));
    }
    pass_back(values, status, context)
}

/// `exit name(values)` evaluates its expressions left to right, stores them directly into the
/// target `when` handler's variables, and branches to its body (§12.4).
fn codegen_exit<'ctx>(
    name: &str,
    values: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let evaluated = evaluate_all(values, context)?;
    let target = context
        .resolve_handler(name)
        .ok_or_else(|| CodeGenError::BuildFailed(format!("exit '{name}' has no target handler")))?;
    let HandlerBinding::Values(vars) = &target.binding else {
        return Err(CodeGenError::BuildFailed(format!(
            "exit '{name}' target handler does not accept exit"
        )));
    };
    if !values
        .iter()
        .map(|value| &value.typ)
        .eq(vars.iter().map(|(_, typ)| typ))
    {
        return Err(CodeGenError::BuildFailed(format!(
            "exit '{name}' values don't match its target handler's types"
        )));
    }
    for ((var_ptr, _), value) in vars.iter().zip(evaluated) {
        context.builder.build_store(*var_ptr, value)?;
    }
    Destination::Handler(target.body_block).branch(context)
}

/// Store the values of `exps` in the caller's buffer and return `status`. Every value is
/// evaluated before any slot is written, so one that fails leaves no partial outcome.
fn pass_back<'ctx>(
    exps: &[TypedExpression],
    status: u64,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let values = evaluate_all(exps, context)?;
    let out = caller_buffer(context)?;
    store_slots(out, exps, values, context)?;
    return_status(status, context)
}

fn store_slots<'ctx>(
    buffer: PointerValue<'ctx>,
    exps: &[TypedExpression],
    values: Vec<BasicValueEnum<'ctx>>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    for (index, (value, exp)) in (0u32..).zip(values.into_iter().zip(exps)) {
        store_slot(buffer, index, value, &exp.typ, context)?;
    }
    Ok(())
}

fn codegen_multi_assign<'ctx>(
    names: &[String],
    exps: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    if names.len() != exps.len() {
        return Err(CodeGenError::BuildFailed(format!(
            "multiple assignment has {} targets and {} expressions",
            names.len(),
            exps.len()
        )));
    }
    let vars = lookup_vars(names, context)?;
    // Evaluate every right-hand expression before any store so reads see the old values.
    let values = evaluate_all(exps, context)?;
    store_vars(&vars, values, context)
}

fn codegen_while<'ctx>(
    condition: &TypedExpression,
    body: &Body,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let function = context.current_function()?;
    let cond_bb = context.context.append_basic_block(function, "whilecond");
    let body_bb = context.context.append_basic_block(function, "whilebody");
    let exit_bb = context.context.append_basic_block(function, "whileexit");

    context.builder.build_unconditional_branch(cond_bb)?;

    // The condition is re-evaluated before every iteration.
    context.builder.position_at_end(cond_bb);
    let cond_val = branch_condition(condition, "whilecond", context)?;
    context
        .builder
        .build_conditional_branch(cond_val, body_bb, exit_bb)?;

    context.builder.position_at_end(body_bb);
    let targets = LoopTargets {
        continue_block: cond_bb,
        break_block: exit_bb,
    };
    context.with_loop(targets, || context.with_scope(|| body.codegen(context)))?;
    if !body.terminates() {
        context.builder.build_unconditional_branch(cond_bb)?;
    }

    // Blocks emitted for the body (e.g. nested loops) were appended after `exit_bb`. Move it
    // back to the end so the blocks are laid out in source order.
    move_block_to_end(function, exit_bb)?;
    context.builder.position_at_end(exit_bb);
    Ok(())
}

struct HandlerBody<'a, 'ctx> {
    body_block: BasicBlock<'ctx>,
    bound_vars: Vec<(&'a str, PointerValue<'ctx>, &'a TypeSpec)>,
    body: &'a Body,
}

fn codegen_except<'ctx>(
    statement: &Statement,
    handlers: &[WhenHandler],
    others: Option<&OthersHandler>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let function = context.current_function()?;

    let mut body_plans = Vec::with_capacity(handlers.len() + usize::from(others.is_some()));
    let mut targets = Vec::with_capacity(handlers.len());
    for handler in handlers {
        let mut bound_vars = Vec::new();
        let binding = match &handler.args {
            HandlerArgs::Vars(handler_vars) => {
                let mut vars = Vec::with_capacity(handler_vars.len());
                for (name, typ) in handler_vars {
                    let ptr = context.build_entry_alloca(typ.to_basic_type(context), name)?;
                    bound_vars.push((name.as_str(), ptr, typ));
                    vars.push((ptr, typ.clone()));
                }
                HandlerBinding::Values(vars)
            }
            HandlerArgs::Ignored => HandlerBinding::Ignore,
        };
        let label = format!("when.{}", handler.names.join("_"));
        let body_block = context.context.append_basic_block(function, &label);
        targets.push(WhenTarget {
            names: handler.names.clone(),
            target: HandlerTarget {
                binding,
                body_block,
            },
        });
        body_plans.push(HandlerBody {
            body_block,
            bound_vars,
            body: &handler.body,
        });
    }

    let others_target = others
        .map(|handler| -> Result<HandlerTarget<'ctx>, CodeGenError> {
            let mut bound_vars = Vec::new();
            let binding = match &handler.var {
                Some(name) => {
                    let ptr = context
                        .build_entry_alloca(TypeSpec::String.to_basic_type(context), name)?;
                    bound_vars.push((name.as_str(), ptr, &TypeSpec::String));
                    HandlerBinding::Name(ptr)
                }
                None => HandlerBinding::Ignore,
            };
            let body_block = context.context.append_basic_block(function, "others");
            body_plans.push(HandlerBody {
                body_block,
                bound_vars,
                body: &handler.body,
            });
            Ok(HandlerTarget {
                binding,
                body_block,
            })
        })
        .transpose()?;

    let after_bb = context.context.append_basic_block(function, "after_except");

    // The attached statement is not a scoping unit (§8.1), so declarations in it stay visible
    // in the handlers and after the `except` statement.
    let frame = HandlerFrame {
        handlers: targets,
        others: others_target,
    };
    context.with_handlers(frame, || statement.codegen(context))?;

    let mut reaches_after = !statement.terminates();
    if reaches_after {
        context.builder.build_unconditional_branch(after_bb)?;
    }

    for plan in body_plans {
        move_block_to_end(function, plan.body_block)?;
        context.builder.position_at_end(plan.body_block);
        context.with_scope(|| {
            for (name, ptr, typ) in &plan.bound_vars {
                context.add_symbol(name, *ptr, typ)?;
            }
            plan.body.codegen(context)
        })?;
        if !plan.body.terminates() {
            context.builder.build_unconditional_branch(after_bb)?;
            reaches_after = true;
        }
    }

    move_block_to_end(function, after_bb)?;
    context.builder.position_at_end(after_bb);
    if !reaches_after {
        context.builder.build_unreachable()?;
    }
    Ok(())
}

/// Move `block` to the end of `function` so nested control-flow blocks appear in source order.
fn move_block_to_end<'ctx>(
    function: FunctionValue<'ctx>,
    block: BasicBlock<'ctx>,
) -> Result<(), CodeGenError> {
    if let Some(last_bb) = function.get_last_basic_block() {
        if last_bb != block {
            block.move_after(last_bb).map_err(|()| {
                CodeGenError::BuildFailed("failed to reorder basic block".to_owned())
            })?;
        }
    }
    Ok(())
}

fn codegen_if<'ctx>(
    condition: &TypedExpression,
    then: &Body,
    else_: Option<&Body>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let cond_val = branch_condition(condition, "ifcond", context)?;

    let function = context.current_function()?;
    let then_bb = context.context.append_basic_block(function, "then");
    let else_bb = context.context.append_basic_block(function, "else");
    let merge_bb = context.context.append_basic_block(function, "ifcont");

    context
        .builder
        .build_conditional_branch(cond_val, then_bb, else_bb)?;

    context.builder.position_at_end(then_bb);
    context.with_scope(|| then.codegen(context))?;
    let then_reaches_merge = !then.terminates();
    if then_reaches_merge {
        context.builder.build_unconditional_branch(merge_bb)?;
    }

    context.builder.position_at_end(else_bb);
    if let Some(else_) = else_ {
        context.with_scope(|| else_.codegen(context))?;
    }
    let else_reaches_merge = !else_.is_some_and(Body::terminates);
    if else_reaches_merge {
        context.builder.build_unconditional_branch(merge_bb)?;
    }

    context.builder.position_at_end(merge_bb);
    if !then_reaches_merge && !else_reaches_merge {
        context.builder.build_unreachable()?;
    }
    Ok(())
}

/// Evaluate the subject once, then switch on its tag to the arm that names it, or to `others`.
fn codegen_tagcase<'ctx>(
    subject: &TypedExpression,
    arms: &[TagArm],
    others: Option<&Body>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let (TypeSpec::Oneof(tag_types) | TypeSpec::Variant(tag_types)) = &subject.typ else {
        return Err(CodeGenError::UnsupportedType);
    };
    let BasicValueEnum::PointerValue(object) = evaluate(subject, context)? else {
        return Err(CodeGenError::UnsupportedType);
    };
    let tag = load_tag(object, context)?;

    let function = context.current_function()?;
    let mut cases = Vec::new();
    let mut arm_blocks = Vec::with_capacity(arms.len());
    for arm in arms {
        let names = arm
            .tags
            .iter()
            .map(|&index| {
                let field = tag_types.as_slice().get(index).ok_or_else(|| {
                    CodeGenError::BuildFailed(format!("tag index {index} is out of range"))
                })?;
                Ok(field.name.as_str())
            })
            .collect::<Result<Vec<_>, CodeGenError>>()?;
        let block = context
            .context
            .append_basic_block(function, &format!("tag.{}", names.join("_")));
        for &index in &arm.tags {
            let value = context.context.i64_type().const_int(index as u64, false);
            cases.push((value, block));
        }
        arm_blocks.push(block);
    }
    let default_name = if others.is_some() {
        "others"
    } else {
        "invalid_tag"
    };
    let default_bb = context.context.append_basic_block(function, default_name);
    let merge_bb = context.context.append_basic_block(function, "tagcase_end");
    context.builder.build_switch(tag, default_bb, &cases)?;

    let mut reaches_merge = false;
    for (arm, block) in arms.iter().zip(arm_blocks) {
        move_block_to_end(function, block)?;
        context.builder.position_at_end(block);
        context.with_scope(|| {
            if let Some((name, typ)) = &arm.binding {
                let var = declare(name, typ, context)?;
                let value = load_value(object, typ, context)?;
                var.store(value, context)?;
            }
            arm.body.codegen(context)
        })?;
        if !arm.body.terminates() {
            context.builder.build_unconditional_branch(merge_bb)?;
            reaches_merge = true;
        }
    }

    move_block_to_end(function, default_bb)?;
    context.builder.position_at_end(default_bb);
    match others {
        Some(body) => {
            context.with_scope(|| body.codegen(context))?;
            if !body.terminates() {
                context.builder.build_unconditional_branch(merge_bb)?;
                reaches_merge = true;
            }
        }
        // Semantic analysis allows no `others` only when the arms name every tag.
        None => {
            context.builder.build_unreachable()?;
        }
    }

    move_block_to_end(function, merge_bb)?;
    context.builder.position_at_end(merge_bb);
    if !reaches_merge {
        context.builder.build_unreachable()?;
    }
    Ok(())
}

/// Branch to one of the innermost loop's targets, for `break` or `continue`.
fn branch_to_loop<'ctx>(
    target: impl FnOnce(LoopTargets<'ctx>) -> BasicBlock<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    // Semantic analysis rejects `break` and `continue` outside a loop.
    let targets = context.innermost_loop().ok_or_else(|| {
        CodeGenError::BuildFailed("break or continue outside of a loop".to_owned())
    })?;
    context
        .builder
        .build_unconditional_branch(target(targets))?;
    Ok(())
}

/// Emit a `bool` condition as the `i1` that a conditional branch takes.
fn branch_condition<'ctx>(
    condition: &TypedExpression,
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    let value = evaluate(condition, context)?;
    Ok(context.builder.build_int_compare(
        inkwell::IntPredicate::NE,
        value.into_int_value(),
        context.context.bool_type().const_zero(),
        name,
    )?)
}

/// Allocate a new variable and add it to the current scope.
pub(super) fn declare<'ctx>(
    name: &str,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<Symbol<'ctx>, CodeGenError> {
    let ptr = context.build_entry_alloca(typ.to_basic_type(context), name)?;
    let assignment = if context.function.borrow().checked.contains(name) {
        let boolean = context.context.bool_type();
        let bit = context.build_entry_alloca(boolean.into(), &format!("{name}.assigned"))?;
        // The slot is reused, but each execution of the declaration starts unset.
        context.builder.build_store(bit, boolean.const_zero())?;
        Assignment::Tracked(bit)
    } else {
        Assignment::Elided
    };
    let symbol = Symbol {
        ptr,
        typ: typ.clone(),
        assignment,
    };
    context.bind_symbol(name, symbol.clone())?;
    Ok(symbol)
}

pub(super) fn evaluate<'ctx>(
    exp: &TypedExpression,
    context: &CodeGenContext<'ctx>,
) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
    BasicValueEnum::try_from(exp.codegen(context)?).map_err(|()| CodeGenError::UnsupportedType)
}

fn lookup_vars<'ctx>(
    names: &[String],
    context: &CodeGenContext<'ctx>,
) -> Result<Vec<Symbol<'ctx>>, CodeGenError> {
    names.iter().map(|name| context.variable(name)).collect()
}

fn store_vars<'ctx>(
    vars: &[Symbol<'ctx>],
    values: Vec<BasicValueEnum<'ctx>>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    for (var, value) in vars.iter().zip(values) {
        var.store(value, context)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::error::CodeGenError;
    use crate::semantic::sem_tree::{
        Body, Expression, Primary, Statement, TypeSpec, TypedExpression,
    };
    use crate::testing::utils::snapshot_codegen_context;

    fn block(statements: Vec<Statement>) -> Statement {
        Statement::Block(Body { statements })
    }

    fn declare(name: &str) -> Statement {
        Statement::Decl {
            vars: vec![name.to_owned()],
            typ: TypeSpec::Int,
        }
    }

    #[test]
    fn a_read_without_an_assignment_proof_requires_a_bit() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "test");
        let function = context
            .module
            .add_function("f", llvm.void_type().fn_type(&[], false), None);
        context
            .builder
            .position_at_end(llvm.append_basic_block(function, "entry"));
        declare("x").codegen(&context).unwrap();
        let before = context.get_ir();
        assert!(context.load_for_symbol("x").is_err());
        assert_eq!(context.get_ir(), before);
        context.builder.build_return(None).unwrap();
        context.module.verify().unwrap();
    }

    #[test]
    fn failed_block_restores_scopes_for_later_statements() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "test");
        let function = context
            .module
            .add_function("f", llvm.i64_type().fn_type(&[], false), None);
        context
            .builder
            .position_at_end(llvm.append_basic_block(function, "entry"));
        declare("existing").codegen(&context).unwrap();

        // `missing` is never declared, so codegen fails inside the nested block after `local`
        // has been added to the block's scope.
        let failing = block(vec![
            declare("local"),
            block(vec![Statement::Assign {
                name: "missing".to_owned(),
                exp: TypedExpression {
                    typ: TypeSpec::Int,
                    exp: Expression::Primary(Primary::IntLiteral(1)),
                },
            }]),
        ]);
        assert_eq!(
            failing.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing".to_owned())
        );
        assert_eq!(context.function.borrow().scopes.len(), 1);
        assert!(context.get_symbol("local").is_none());
        assert!(context.get_symbol("existing").is_some());

        // The failed block's names are gone, so the same context can declare them again.
        block(vec![declare("local")]).codegen(&context).unwrap();
        declare("local").codegen(&context).unwrap();
        assert_eq!(context.function.borrow().scopes.len(), 1);
    }

    #[test]
    fn failed_while_body_leaves_the_loop_and_its_scope() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "test");
        let function = context
            .module
            .add_function("f", llvm.i64_type().fn_type(&[], false), None);
        context
            .builder
            .position_at_end(llvm.append_basic_block(function, "entry"));

        let failing = Statement::While {
            condition: TypedExpression {
                typ: TypeSpec::Bool,
                exp: Expression::Primary(Primary::BoolLiteral(true)),
            },
            body: Body {
                statements: vec![
                    declare("loop_local"),
                    Statement::Assign {
                        name: "missing".to_owned(),
                        exp: TypedExpression {
                            typ: TypeSpec::Int,
                            exp: Expression::Primary(Primary::IntLiteral(1)),
                        },
                    },
                ],
            },
        };
        assert_eq!(
            failing.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing".to_owned())
        );
        assert_eq!(context.function.borrow().scopes.len(), 1);
        assert!(context.innermost_loop().is_none());
        assert!(context.get_symbol("loop_local").is_none());
    }

    #[test]
    fn failed_if_branches_restore_scopes_for_later_statements() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "test");
        let function = context
            .module
            .add_function("f", llvm.i64_type().fn_type(&[], false), None);
        context
            .builder
            .position_at_end(llvm.append_basic_block(function, "entry"));
        declare("existing").codegen(&context).unwrap();

        let assign_missing = |name: &str| Statement::Assign {
            name: name.to_owned(),
            exp: TypedExpression {
                typ: TypeSpec::Int,
                exp: Expression::Primary(Primary::IntLiteral(1)),
            },
        };
        let cond = || TypedExpression {
            typ: TypeSpec::Bool,
            exp: Expression::Primary(Primary::BoolLiteral(true)),
        };

        let failing_then = Statement::If {
            condition: cond(),
            then: Body {
                statements: vec![declare("then_local"), assign_missing("missing_then")],
            },
            else_: None,
        };
        assert_eq!(
            failing_then.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing_then".to_owned())
        );
        assert_eq!(context.function.borrow().scopes.len(), 1);
        assert!(context.get_symbol("then_local").is_none());
        assert!(context.get_symbol("existing").is_some());

        let failing_else = Statement::If {
            condition: cond(),
            then: Body {
                statements: vec![declare("then_local")],
            },
            else_: Some(Body {
                statements: vec![declare("else_local"), assign_missing("missing_else")],
            }),
        };
        assert_eq!(
            failing_else.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing_else".to_owned())
        );
        assert_eq!(context.function.borrow().scopes.len(), 1);
        assert!(context.get_symbol("then_local").is_none());
        assert!(context.get_symbol("else_local").is_none());
        assert!(context.get_symbol("existing").is_some());

        declare("then_local").codegen(&context).unwrap();
        declare("else_local").codegen(&context).unwrap();
        assert_eq!(context.function.borrow().scopes.len(), 1);
    }
}
