use super::error::CodeGenError;
use super::inkwell_utils::EnumToBasic;
use super::{CodeGen, CodeGenContext};
use crate::parser::ast;

use inkwell::values::AnyValueEnum;

/// Code generation for routines and routine bodies.

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for ast::Statement
where
    'ctx: 'ir,
{
    #[allow(unreachable_patterns)]
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        match self {
            ast::Statement::Return(expr) => {
                let ret_val = expr[0].codegen(context)?;
                let basic_val = ret_val.to_basic_value()?;
                context
                    .builder
                    .build_return(Some(&basic_val))
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to generate return statement in LLVM.".to_owned(),
                    )))?;
                Ok(ret_val)
            }
            _ => Err(CodeGenError::Unimplemented),
        }
    }
}
