//! Code generation for routines and routine bodies.

use super::error::CodeGenError;
use super::{CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

use inkwell::values::AnyValueEnum;

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::RoutineBody
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        let mut last_val = None;
        for stmt in &self.statements {
            last_val = Some(stmt.codegen(context)?);
            // If this is a return statement, then we don't want to emit more code to
            // avoid LLVM problems
            if stmt.terminates() {
                break;
            }
        }
        last_val.ok_or(CodeGenError::EmptyRoutineBody)
    }
}
