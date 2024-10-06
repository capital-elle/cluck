use super::error::CodeGenError;
use super::{CodeGen, CodeGenContext};
use crate::parser::ast;

use inkwell::values::{AnyValue, AnyValueEnum};

/// Code generation for routines and routine bodies.

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for ast::Expression
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        match self {
            ast::Expression::Primary(p) => p.codegen(context),
            _ => Err(CodeGenError::Unimplemented),
        }
    }
}

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for ast::Primary
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        match self {
            ast::Primary::IntLiteral(i) => {
                let v = context
                    .context
                    .i64_type()
                    .const_int(*i as u64, false)
                    .as_any_value_enum();
                Ok(v.as_any_value_enum())
            }
            _ => Err(CodeGenError::Unimplemented),
        }
    }
}
