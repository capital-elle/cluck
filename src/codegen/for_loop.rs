//! A for body runs on the iterator's stack, once per yield.

use inkwell::values::{BasicMetadataValueEnum, FunctionValue, PointerValue};
use inkwell::AddressSpace;

use super::{
    iter_symbol, outcome, to_call_arg, typespec::LLVMTypes, CodeGen, CodeGenContext, CodeGenError,
    LoopTargets, Symbol,
};
use crate::semantic::analyzer::Outputs;
use crate::semantic::sem_tree::{Body, TypeSpec, TypedExpression};

#[derive(Debug)]
pub(super) struct BodyState<'ctx> {
    pub out: PointerValue<'ctx>,
    pub stop: PointerValue<'ctx>,
    // Until transfers to outer handlers are supported, reject only sites that
    // could reach one. A handler for the iterator's own signals is still valid.
    pub outer_names: Vec<String>,
    pub outer_others: bool,
}

pub(super) fn codegen_for<'ctx>(
    vars: &[(String, TypeSpec)],
    iterator: &str,
    args: &[TypedExpression],
    body: &Body,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let function = context
        .module
        .get_function(&iter_symbol(iterator))
        .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(iterator.to_owned()))?;
    let signature = context.iterator_signature(iterator)?;
    let Outputs::Yields(yields) = &signature.outputs else {
        return Err(CodeGenError::UnsupportedType);
    };
    if !vars.iter().map(|(_, typ)| typ).eq(yields) {
        return Err(CodeGenError::BuildFailed(
            "loop variables don't match iterator yields".to_owned(),
        ));
    }
    for (name, typ) in vars {
        // Only the argument expressions see this binding. The callback rebinds
        // the same storage as an ordinary local when the iterator yields.
        let ptr = context.build_entry_alloca(typ.to_basic_type(context), name)?;
        context.bind_symbol(
            name,
            Symbol {
                ptr,
                typ: typ.clone(),
                awaiting_yield: true,
            },
        )?;
    }
    let arguments = args
        .iter()
        .map(|arg| to_call_arg(arg.codegen(context)?))
        .collect::<Result<Vec<_>, _>>()?;
    let int = context.context.i32_type();
    let stop = context.build_entry_alloca(int.into(), "for.stop")?;
    let (callback, env) = emit_body(vars, body, stop, context)?;
    let mut call_args: Vec<BasicMetadataValueEnum> = vec![
        callback.as_global_value().as_pointer_value().into(),
        env.into(),
    ];
    call_args.extend(arguments);
    context.builder.build_store(stop, int.const_zero())?;
    outcome::call_routine(function, &call_args, &signature.signals, context)?;

    dispatch_stop(stop, context)
}

fn emit_body<'ctx>(
    vars: &[(String, TypeSpec)],
    body: &Body,
    stop: PointerValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(FunctionValue<'ctx>, PointerValue<'ctx>), CodeGenError> {
    let parent = context.current_function()?;
    let name = context.get_name(&format!("{}.for", parent.get_name().to_string_lossy()));
    let ptr = context.context.ptr_type(AddressSpace::default());
    let int = context.context.i32_type();
    let out = outcome::caller_buffer(context)?;
    let state = context.function.borrow();
    let signals = state.routine_signals.clone();
    let mut locals = vec![];
    for scope in &state.scopes {
        let start = locals.len();
        locals.extend(scope.clone());
        locals[start..].sort_unstable_by(|a, b| a.0.cmp(&b.0));
    }
    let mut outer_names = vec![];
    let mut outer_others = false;
    if let Some(outer) = &state.for_body {
        outer_names.clone_from(&outer.outer_names);
        outer_others = outer.outer_others;
    }
    for frame in &state.handlers {
        outer_others |= frame.others.is_some();
        for handler in &frame.handlers {
            outer_names.extend_from_slice(&handler.names);
        }
    }
    drop(state);

    let mut captures = vec![];
    let callback = context.emit_nested_function(
        &name,
        int.fn_type(&[ptr.into(), ptr.into()], false),
        signals,
        outcome::body_slots(body, context)?,
        |callback| {
            let env = callback.get_nth_param(0).unwrap().into_pointer_value();
            let values = callback.get_nth_param(1).unwrap().into_pointer_value();
            env.set_name("env");
            values.set_name("values");
            // Record each address at the same time as emitting its load, so the two
            // sides of the private environment cannot disagree about slot order.
            let mut capture = |address, label: &str| -> Result<_, CodeGenError> {
                let slot = env_slot(env, captures.len(), context)?;
                captures.push(address);
                Ok(context
                    .builder
                    .build_load(ptr, slot, label)?
                    .into_pointer_value())
            };
            let stop = capture(stop, "stop")?;
            let out = capture(out, "out")?;
            context.function.borrow_mut().for_body = Some(BodyState {
                stop,
                out,
                outer_names,
                outer_others,
            });
            for (name, symbol) in locals {
                let address = if symbol.ptr.is_const() {
                    symbol.ptr
                } else {
                    capture(symbol.ptr, &name)?
                };
                context.add_symbol(&name, address, &symbol.typ)?;
            }
            emit_item(callback, values, vars, body, context)
        },
    )?;
    let size = u32::try_from(captures.len())
        .map_err(|_| CodeGenError::BuildFailed("too many captured variables".to_owned()))?;
    let env = context.build_entry_alloca(ptr.array_type(size).into(), "for.env")?;
    for (index, address) in captures.into_iter().enumerate() {
        context
            .builder
            .build_store(env_slot(env, index, context)?, address)?;
    }
    Ok((callback, env))
}

fn emit_item<'ctx>(
    callback: FunctionValue<'ctx>,
    values: PointerValue<'ctx>,
    vars: &[(String, TypeSpec)],
    body: &Body,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    for (index, (name, typ)) in (0u32..).zip(vars) {
        let value = outcome::load_slot(values, index, typ, "item", context)?;
        let dest = context
            .get_symbol(name)
            .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.clone()))?;
        context.builder.build_store(dest, value)?;
    }
    let targets = LoopTargets {
        continue_block: context.context.append_basic_block(callback, "for.next"),
        break_block: context.context.append_basic_block(callback, "for.break"),
    };
    context.with_loop(targets, || body.codegen(context))?;
    if !body.terminates() {
        context
            .builder
            .build_unconditional_branch(targets.continue_block)?;
    }
    context.builder.position_at_end(targets.continue_block);
    outcome::return_status(0, context)?;
    context.builder.position_at_end(targets.break_block);
    outcome::return_status(1, context)
}

fn dispatch_stop<'ctx>(
    stop: PointerValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let parent = context.current_function()?;
    let int = context.context.i32_type();
    let code = context
        .builder
        .build_load(int, stop, "stop.code")?
        .into_int_value();
    let after = context.context.append_basic_block(parent, "for.after");
    let failure = context.context.append_basic_block(parent, "for.failure");
    let bad = context.context.append_basic_block(parent, "for.bad_stop");
    context.builder.build_switch(
        code,
        bad,
        &[
            (int.const_zero(), after),
            (int.const_int(1, false), failure),
        ],
    )?;
    context.builder.position_at_end(bad);
    context.builder.build_unreachable()?;
    context.builder.position_at_end(failure);
    propagate_failure(context)?;
    context.builder.position_at_end(after);
    Ok(())
}

// An implicit failure has already written the message to the routine's %out.
// Stop each enclosing iterator before returning failure from the routine.
pub(super) fn propagate_failure(context: &CodeGenContext<'_>) -> Result<(), CodeGenError> {
    if let Some(body) = &context.function.borrow().for_body {
        context
            .builder
            .build_store(body.stop, context.context.i32_type().const_int(1, false))?;
        return outcome::return_status(1, context);
    }
    outcome::return_status(outcome::FAILURE, context)
}

fn env_slot<'ctx>(
    env: PointerValue<'ctx>,
    index: usize,
    context: &CodeGenContext<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    let index = context.context.i64_type().const_int(index as u64, false);
    // SAFETY: each load corresponds to one pointer in the caller's captures array.
    Ok(unsafe {
        context.builder.build_in_bounds_gep(
            context.context.ptr_type(AddressSpace::default()),
            env,
            &[index],
            "env.slot",
        )?
    })
}
