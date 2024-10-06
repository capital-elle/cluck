use super::error::CodeGenError;
use super::{CodeGen, CodeGenContext};
use crate::parser::ast;

use inkwell::values::AnyValueEnum;

/// Code generation for routines and routine bodies.

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for ast::RoutineBody
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        let mut last_val = None;
        for stmt in &self.statements {
            last_val = Some(stmt.codegen(context)?);
        }
        Ok(last_val.unwrap())
    }
}
