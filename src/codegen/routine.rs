//! Code generation for routines and routine bodies.

use super::error::CodeGenError;
use super::statement::codegen_statements;
use super::typespec::LLVMTypes;
use super::{CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::GlobalValue;

impl sem_tree::RoutineBody {
    /// Emit the body of routine `routine`: its own variables, then its statements.
    pub(super) fn codegen<'ctx>(
        &self,
        routine: &str,
        context: &CodeGenContext<'ctx>,
    ) -> Result<(), CodeGenError> {
        codegen_own_vars(routine, &self.own_vars, context)?;
        codegen_statements(&self.statements, context)
    }
}

/// Bind each of routine `routine`'s own variables to a module global in the current scope, and
/// emit code that runs their initializers on the routine's first call.
fn codegen_own_vars<'ctx>(
    routine: &str,
    own_vars: &[sem_tree::OwnVar],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    // Routine and variable names never contain a dot, so these symbols can't collide.
    for (name, typ) in own_vars.iter().flat_map(|own_var| &own_var.vars) {
        let global = internal_global(
            typ.to_basic_type(context),
            &format!("CLU_own_{routine}.{name}"),
            context,
        );
        context.add_symbol(name, global.as_pointer_value(), typ)?;
    }

    let inits: Vec<_> = own_vars
        .iter()
        .filter_map(|own_var| own_var.init.as_ref())
        .collect();
    if inits.is_empty() {
        return Ok(());
    }
    let bool_type = context.context.bool_type();
    let started = internal_global(bool_type, &format!("CLU_own_init_{routine}"), context);
    let check_block = context
        .builder
        .get_insert_block()
        .ok_or_else(|| CodeGenError::BuildFailed("builder has no insert block".to_owned()))?;
    let function = check_block
        .get_parent()
        .ok_or_else(|| CodeGenError::BuildFailed("builder has no function".to_owned()))?;
    let was_started = context
        .builder
        .build_load(bool_type, started.as_pointer_value(), "own.started")?
        .into_int_value();

    // The flag is set before any initializer runs, so initialization belongs to the first call
    // alone. A call that reaches the routine again while the initializers are running, or after
    // one of them failed, skips them (see cluck_internals/exceptions.md).
    let init_block = context.context.append_basic_block(function, "own.init");
    context.builder.position_at_end(init_block);
    context
        .builder
        .build_store(started.as_pointer_value(), bool_type.const_all_ones())?;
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
