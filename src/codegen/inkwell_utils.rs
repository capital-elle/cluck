//! Small helpers over Inkwell's API that code generation shares.

use inkwell::intrinsics::Intrinsic;
use inkwell::types::BasicTypeEnum;
use inkwell::values::{FunctionValue, IntValue};

use super::error::CodeGenError;
use super::CodeGenContext;

/// Declare (or find) an LLVM intrinsic in the module.
pub(super) fn intrinsic_function<'ctx>(
    context: &CodeGenContext<'ctx>,
    name: &str,
    overload_types: &[BasicTypeEnum<'ctx>],
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    Intrinsic::find(name)
        .and_then(|intrinsic| intrinsic.get_declaration(&context.module, overload_types))
        .ok_or_else(|| CodeGenError::LLVMError(format!("LLVM intrinsic {name} is unavailable")))
}

/// The `llvm.trap` intrinsic, which aborts the program.
pub(super) fn trap_function<'ctx>(
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    intrinsic_function(context, "llvm.trap", &[])
}

/// Abort the program if `condition` is true, and continue in a new block otherwise.
pub(super) fn trap_if<'ctx>(
    context: &CodeGenContext<'ctx>,
    condition: IntValue<'ctx>,
    name: &str,
) -> Result<(), CodeGenError> {
    let builder = &context.builder;
    let function = context.current_function()?;
    let trap = trap_function(context)?;
    let trap_bb = context.context.append_basic_block(function, name);
    let continue_bb = context
        .context
        .append_basic_block(function, &format!("{name}.ok"));
    builder.build_conditional_branch(condition, trap_bb, continue_bb)?;
    builder.position_at_end(trap_bb);
    builder.build_call(trap, &[], "")?;
    builder.build_unreachable()?;
    builder.position_at_end(continue_bb);
    Ok(())
}
