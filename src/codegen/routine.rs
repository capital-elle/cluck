//! Code generation for routines and routine bodies.

use super::error::CodeGenError;
use super::statement::codegen_statements;
use super::{CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

use inkwell::values::AnyValueEnum;

impl<'ctx> CodeGen<'ctx> for sem_tree::RoutineBody {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        codegen_statements(&self.statements, context)?.ok_or(CodeGenError::EmptyRoutineBody)
    }
}
