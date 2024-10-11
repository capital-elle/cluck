use super::error::CodeGenError;
use super::inkwell_utils::EnumToBasic;
use super::typespec::LLVMTypes;
use super::{CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

use inkwell::values::{AnyValue, AnyValueEnum};

/// Code generation for routines and routine bodies.

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::Statement
where
    'ctx: 'ir,
{
    #[allow(unreachable_patterns)]
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        match self {
            sem_tree::Statement::Return(expr) => {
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
            sem_tree::Statement::InitializeVariable { name, typ, exp } => {
                // start by allocating the variable
                let var = context
                    .builder
                    .build_alloca(typ.to_basic_type(context), name)
                    .unwrap();
                context.add_symbol(name, var)?;

                // start by  emit the intialization code
                let init_val = exp.codegen(context)?;
                // store the value in the variable
                context
                    .builder
                    .build_store(var, init_val.to_basic_value()?)
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to generate store statement in LLVM.".to_owned(),
                    )))?;

                Ok(context.context.i32_type().const_zero().as_any_value_enum()) // We're not returning anything here
            }
            _ => Err(CodeGenError::Unimplemented),
        }
    }
}
