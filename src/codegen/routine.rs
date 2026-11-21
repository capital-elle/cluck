//! Code generation for routines and routine bodies.

use super::error::CodeGenError;
use super::statement::codegen_statements;
use super::{CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

use inkwell::values::{AnyValue, AnyValueEnum};

impl<'ctx> CodeGen<'ctx> for sem_tree::RoutineBody {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        codegen_statements(&self.statements, context)?;
        Ok(context.context.i32_type().const_zero().as_any_value_enum())
    }
}
