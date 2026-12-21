//! A for body runs on the iterator's stack, once per yield.

use inkwell::basic_block::BasicBlock;
use inkwell::values::{BasicMetadataValueEnum, FunctionValue, PointerValue};
use inkwell::AddressSpace;

use super::any::{convert_all, includes};
use super::builtin_value::iterator_function;
use super::{
    codegen_args, iter_symbol, outcome, statement::declare, Assignment, CodeGenContext,
    CodeGenError, HandlerBinding, LoopTargets,
};
use crate::semantic::analyzer::Outputs;
use crate::semantic::sem_tree::{Body, IteratorTarget, TypeSpec, TypedExpression};

#[derive(Debug)]
pub(super) struct BodyState<'ctx> {
    pub out: PointerValue<'ctx>,
    pub stop: PointerValue<'ctx>,
    stops: Vec<(Destination<'ctx>, BasicBlock<'ctx>)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Destination<'ctx> {
    Handler(BasicBlock<'ctx>),
    Return(u64),
}

pub(super) fn codegen_for<'ctx>(
    declares: bool,
    vars: &[(String, TypeSpec)],
    iterator: &IteratorTarget,
    args: &[TypedExpression],
    body: &Body,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let signature = context.iterator_signature(iterator)?;
    let Outputs::Yields(yields) = &signature.outputs else {
        return Err(CodeGenError::UnsupportedType);
    };
    let types = || vars.iter().map(|(_, typ)| typ);
    if types().len() != yields.len() || !types().zip(yields).all(|(to, from)| includes(to, from)) {
        return Err(CodeGenError::BuildFailed(
            "loop variables don't match iterator yields".to_owned(),
        ));
    }
    if declares {
        for (name, typ) in vars {
            declare(name, typ, context)?;
        }
    }
    let (function, inst) = match iterator {
        IteratorTarget::Indirect(target) => {
            let (callee, inst) = super::indirect_target(target, args, context)?;
            (callee, Some(inst))
        }
        IteratorTarget::Routine(name) => {
            let function = context
                .module
                .get_function(&iter_symbol(name))
                .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.to_owned()))?;
            (function.into(), None)
        }
        IteratorTarget::Builtin(op) => (iterator_function(op, context)?.into(), None),
    };
    let arguments = codegen_args(args, inst, context)?;
    let int = context.context.i32_type();
    let stop = context.build_entry_alloca(int.into(), "for.stop")?;
    let mut destinations = vec![];
    let (callback, env) = emit_body(vars, yields, body, stop, &mut destinations, context)?;
    let mut call_args: Vec<BasicMetadataValueEnum> = vec![
        callback.as_global_value().as_pointer_value().into(),
        env.into(),
    ];
    call_args.extend(arguments);
    context.builder.build_store(stop, int.const_zero())?;
    outcome::call_routine(function, &call_args, &signature.signals, context)?;

    dispatch_stop(stop, destinations, context)
}

fn emit_body<'ctx>(
    vars: &[(String, TypeSpec)],
    yields: &[TypeSpec],
    body: &Body,
    stop: PointerValue<'ctx>,
    destinations: &mut Vec<Destination<'ctx>>,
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
    let mut handlers = state.handlers.clone();
    let yield_target = state.yield_target;
    drop(state);

    let mut captures = vec![];
    let (mut slots, checked) = outcome::body_storage(body, context)?;
    if !vars.iter().map(|(_, typ)| typ).eq(yields) {
        // Converting an item to any calls libcluck before the body runs.
        slots = slots.max(1);
    }
    let callback = context.emit_nested_function(
        &name,
        int.fn_type(&[ptr.into(), ptr.into()], false),
        signals,
        slots,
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
            let yield_target = match yield_target {
                Some((body, env)) => Some((capture(body, "body")?, capture(env, "body.env")?)),
                None => None,
            };
            for (name, mut symbol) in locals {
                if !symbol.ptr.is_const() {
                    symbol.ptr = capture(symbol.ptr, &name)?;
                    if let Assignment::Tracked(bit) = &mut symbol.assignment {
                        *bit = capture(*bit, &format!("{name}.assigned"))?;
                    }
                }
                context.bind_symbol(&name, symbol)?;
            }
            for frame in &mut handlers {
                for target in frame
                    .handlers
                    .iter_mut()
                    .map(|h| &mut h.target)
                    .chain(&mut frame.others)
                {
                    match &mut target.binding {
                        HandlerBinding::Values(vars) => {
                            for (address, _) in vars {
                                *address = capture(*address, "handler.value")?;
                            }
                        }
                        HandlerBinding::Name(address) => {
                            *address = capture(*address, "handler.name")?
                        }
                        HandlerBinding::Ignore => {}
                    }
                }
            }
            {
                let mut state = context.function.borrow_mut();
                state.checked = checked;
                state.handlers = handlers;
                state.yield_target = yield_target;
                state.for_body = Some(BodyState {
                    stop,
                    out,
                    stops: vec![],
                });
            }
            emit_item(callback, values, vars, yields, body, context)?;
            let body = context.function.borrow_mut().for_body.take().unwrap();
            destinations.extend(body.stops.into_iter().map(|(target, _)| target));
            Ok(())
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
    yields: &[TypeSpec],
    body: &Body,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let item = (0u32..)
        .zip(yields)
        .map(|(index, typ)| outcome::load_slot(values, index, typ, "item", context))
        .collect::<Result<Vec<_>, _>>()?;
    let item = convert_all(item, yields, vars.iter().map(|(_, typ)| typ), context)?;
    for ((name, _), value) in vars.iter().zip(item) {
        context.variable(name)?.store(value, context)?;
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
    context
        .builder
        .build_return(Some(&context.context.i32_type().const_zero()))?;
    context.builder.position_at_end(targets.break_block);
    context
        .builder
        .build_return(Some(&context.context.i32_type().const_int(1, false)))?;
    Ok(())
}

impl<'ctx> Destination<'ctx> {
    pub(super) fn branch(self, context: &CodeGenContext<'ctx>) -> Result<(), CodeGenError> {
        let target = destination_block(self, context)?;
        context.builder.build_unconditional_branch(target)?;
        Ok(())
    }
}

// A destination can be several callbacks away. Each loop assigns its own code
// and forwards the destination, never the inner loop's numeric code.
fn destination_block<'ctx>(
    target: Destination<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<BasicBlock<'ctx>, CodeGenError> {
    let parent = context.current_function()?;
    if let Destination::Handler(block) = target {
        if block.get_parent() == Some(parent) {
            return Ok(block);
        }
    }
    let saved = context.current_block()?;
    let int = context.context.i32_type();
    let mut state = context.function.borrow_mut();
    let block = if let Some(body) = &mut state.for_body {
        if let Some((_, block)) = body.stops.iter().find(|(dest, _)| *dest == target) {
            return Ok(*block);
        }
        let block = context.context.append_basic_block(parent, "for.stop");
        body.stops.push((target, block));
        context.builder.position_at_end(block);
        context
            .builder
            .build_store(body.stop, int.const_int(body.stops.len() as u64, false))?;
        context
            .builder
            .build_return(Some(&int.const_int(1, false)))?;
        block
    } else {
        let Destination::Return(status) = target else {
            return Err(CodeGenError::BuildFailed(
                "handler outside routine".to_owned(),
            ));
        };
        let block = context.context.append_basic_block(parent, "for.return");
        context.builder.position_at_end(block);
        context
            .builder
            .build_return(Some(&int.const_int(status, false)))?;
        block
    };
    context.builder.position_at_end(saved);
    Ok(block)
}

fn dispatch_stop<'ctx>(
    stop: PointerValue<'ctx>,
    destinations: Vec<Destination<'ctx>>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let parent = context.current_function()?;
    let int = context.context.i32_type();
    let code = context
        .builder
        .build_load(int, stop, "stop.code")?
        .into_int_value();
    let after = context.context.append_basic_block(parent, "for.after");
    let bad = context.context.append_basic_block(parent, "for.bad_stop");
    let mut cases = vec![(int.const_zero(), after)];
    for (code, target) in (1..).zip(destinations) {
        cases.push((
            int.const_int(code, false),
            destination_block(target, context)?,
        ));
    }
    context.builder.build_switch(code, bad, &cases)?;
    context.builder.position_at_end(bad);
    context.builder.build_unreachable()?;
    context.builder.position_at_end(after);
    Ok(())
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
