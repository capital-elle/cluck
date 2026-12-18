//! Code generation for routines and routine bodies.

use super::error::CodeGenError;
use super::statement::codegen_statements;
use super::typespec::LLVMTypes;
use super::CodeGenContext;
use crate::semantic::sem_tree;

use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::{GlobalValue, IntValue, PointerValue};

impl sem_tree::RoutineBody {
    /// Emit the body of routine `routine`: the initializers of `cluster`'s own variables if it is
    /// one of that cluster's routines, then its own variables, then its statements. The cluster's
    /// own variables are already in scope.
    pub(super) fn codegen<'ctx>(
        &self,
        routine: &str,
        cluster: Option<&sem_tree::Cluster>,
        context: &CodeGenContext<'ctx>,
    ) -> Result<(), CodeGenError> {
        if context.get_symbol(&format!("{routine}.started")).is_none() {
            bind_own_vars(routine, &self.own_vars, context)?;
        }
        let inits = initializers(&self.own_vars);
        match cluster {
            None => initialize_once(routine, &inits, context)?,
            // Inlining the cluster's initializers in every routine makes them part of whichever
            // routine is called first, so an exception one raises is that routine's (CLU §13.5).
            // They can call this routine, so its flag is claimed first: its own variables belong
            // to this, its first call, not to that inner one.
            Some(cluster) => {
                let routine_started = claim_flag(routine, &inits, context)?;
                initialize_once(&cluster.name, &initializers(&cluster.own_vars), context)?;
                if let Some(was_started) = routine_started {
                    run_unless_started(was_started, None, &inits, context)?;
                }
            }
        }
        codegen_statements(&self.statements, context)
    }
}

/// Bind each of `owner`'s own variables to a module global in the current scope. `owner` is a
/// routine or a cluster.
pub(super) fn bind_own_vars<'ctx>(
    owner: &str,
    own_vars: &[sem_tree::OwnVar],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    // Routine, cluster and variable names never contain a dot, so these symbols can't collide.
    for (name, typ) in own_vars.iter().flat_map(|own_var| &own_var.vars) {
        let global = internal_global(
            typ.to_basic_type(context),
            &format!("CLU_own_{owner}.{name}"),
            context,
        );
        let assigned = internal_global(
            context.context.bool_type(),
            &format!("CLU_own_{owner}.{name}.assigned"),
            context,
        );
        context.bind_symbol(
            name,
            super::Symbol {
                ptr: global.as_pointer_value(),
                typ: typ.clone(),
                assignment: super::Assignment::Tracked(assigned.as_pointer_value()),
            },
        )?;
    }
    Ok(())
}

fn initializers(own_vars: &[sem_tree::OwnVar]) -> Vec<&sem_tree::Statement> {
    own_vars
        .iter()
        .filter_map(|own_var| own_var.init.as_ref())
        .collect()
}

/// Emit code that runs `owner`'s own variable initializers, `inits`, the first time it runs.
fn initialize_once<'ctx>(
    owner: &str,
    inits: &[&sem_tree::Statement],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    if inits.is_empty() {
        return Ok(());
    }
    let flag = init_flag(owner, context);
    let was_started = load_flag(flag, context)?;
    run_unless_started(was_started, Some(flag), inits, context)
}

/// Set `owner`'s flag now, returning whether it was already set, if `owner` has initializers.
fn claim_flag<'ctx>(
    owner: &str,
    inits: &[&sem_tree::Statement],
    context: &CodeGenContext<'ctx>,
) -> Result<Option<IntValue<'ctx>>, CodeGenError> {
    if inits.is_empty() {
        return Ok(None);
    }
    let flag = init_flag(owner, context);
    let was_started = load_flag(flag, context)?;
    set_flag(flag, context)?;
    Ok(Some(was_started))
}

/// The flag that records whether `owner`'s initializers have started. Every routine of a cluster
/// checks the cluster's flag, so it is shared.
fn init_flag<'ctx>(owner: &str, context: &CodeGenContext<'ctx>) -> PointerValue<'ctx> {
    if let Some(flag) = context.get_symbol(&format!("{owner}.started")) {
        return flag;
    }
    let name = format!("CLU_own_init_{owner}");
    context
        .module
        .get_global(&name)
        .unwrap_or_else(|| internal_global(context.context.bool_type(), &name, context))
        .as_pointer_value()
}

fn load_flag<'ctx>(
    flag: PointerValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    Ok(context
        .builder
        .build_load(context.context.bool_type(), flag, "own.started")?
        .into_int_value())
}

fn set_flag<'ctx>(
    flag: PointerValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    context
        .builder
        .build_store(flag, context.context.bool_type().const_all_ones())?;
    Ok(())
}

/// Emit `inits` behind a branch taken when `was_started` is false, first setting `flag` if it
/// isn't already set.
fn run_unless_started<'ctx>(
    was_started: IntValue<'ctx>,
    flag: Option<PointerValue<'ctx>>,
    inits: &[&sem_tree::Statement],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let check_block = context.current_block()?;
    let function = context.current_function()?;

    // The flag is set before any initializer runs, so initialization belongs to the first call
    // alone. A call that reaches the owner again while the initializers are running, or after
    // one of them failed, skips them (see cluck_internals/exceptions.md).
    let init_block = context.context.append_basic_block(function, "own.init");
    context.builder.position_at_end(init_block);
    if let Some(flag) = flag {
        set_flag(flag, context)?;
    }
    for init in inits {
        init.codegen(context)?;
    }
    let body_block = context.context.append_basic_block(function, "own.done");
    context.builder.build_unconditional_branch(body_block)?;

    context.builder.position_at_end(check_block);
    context
        .builder
        .build_conditional_branch(was_started, body_block, init_block)?;
    context.builder.position_at_end(body_block);
    Ok(())
}

/// Add a zero-initialized global that only this module can see.
fn internal_global<'ctx>(
    typ: impl BasicType<'ctx>,
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> GlobalValue<'ctx> {
    let typ = typ.as_basic_type_enum();
    let global = context.module.add_global(typ, None, name);
    global.set_linkage(Linkage::Internal);
    global.set_initializer(&typ.const_zero());
    global
}
