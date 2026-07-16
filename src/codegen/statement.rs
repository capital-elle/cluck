//! Code generation for routines and routine bodies.

use super::error::CodeGenError;
use super::inkwell_utils::EnumToBasic;
use super::typespec::LLVMTypes;
use super::{CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

use inkwell::values::{AnyValue, AnyValueEnum, BasicMetadataValueEnum};

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::Statement
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        match self {
            sem_tree::Statement::Return(expr) => {
                let ret_val = expr[0].codegen(context)?;
                let basic_val = ret_val.to_basic_value()?;
                context
                    .builder
                    .build_return(Some(&basic_val))
                    .map_err(|_| {
                        CodeGenError::LLVMError(
                            "Failed to generate return statement in LLVM.".to_owned(),
                        )
                    })?;
                Ok(ret_val)
            }
            sem_tree::Statement::InitializeVariable { name, typ, exp } => {
                // start by allocating the variable
                let var = context
                    .builder
                    .build_alloca(typ.to_basic_type(context), name)
                    .unwrap();
                context.add_symbol(name, var, typ)?;
                // start by  emit the intialization code
                let init_val = exp.codegen(context)?;
                // store the value in the variable
                let r = context.builder.build_store(var, init_val.to_basic_value()?);
                r.map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate store statement in LLVM.".to_owned(),
                    )
                })?;

                Ok(context.context.i32_type().const_zero().as_any_value_enum()) // We're not returning anything here
            }
            sem_tree::Statement::Decl { vars, typ } => {
                for name in vars {
                    let var = context
                        .builder
                        .build_alloca(typ.to_basic_type(context), name)
                        .unwrap();
                    context.add_symbol(name, var, typ)?;
                }
                Ok(context.context.i32_type().const_zero().as_any_value_enum()) // We're not returning anything here
            }
            sem_tree::Statement::Assign { name, exp } => {
                let var = context
                    .get_symbol(name)
                    .ok_or(CodeGenError::SymbolNotFoundInScope(name.clone()))?;
                let exp_val = exp.codegen(context)?;
                let exp_val = exp_val.to_basic_value()?;
                let r = context.builder.build_store(var, exp_val);
                r.map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate store statement in LLVM.".to_owned(),
                    )
                })?;
                Ok(context.context.i32_type().const_zero().as_any_value_enum()) // We're not returning anything here
            }
            sem_tree::Statement::If {
                condition,
                then,
                else_,
            } => {
                let cond_val = condition.codegen(context)?;
                let cond_val = cond_val.to_basic_value()?;
                let cond_val = context
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::NE,
                        cond_val.into_int_value(),
                        context.context.bool_type().const_zero(),
                        "ifcond",
                    )
                    .map_err(|_| {
                        CodeGenError::LLVMError(
                            "Failed to generate if condition in LLVM.".to_owned(),
                        )
                    })?;

                let my_function = context
                    .builder
                    .get_insert_block()
                    .unwrap()
                    .get_parent()
                    .unwrap();
                let then_bb = context.context.append_basic_block(my_function, "then");
                let else_bb = context.context.append_basic_block(my_function, "else");
                let merge_bb = context.context.append_basic_block(my_function, "ifcont");

                context
                    .builder
                    .build_conditional_branch(cond_val, then_bb, else_bb)
                    .map_err(|_| {
                        CodeGenError::LLVMError(
                            "Failed to generate conditional branch in LLVM.".to_owned(),
                        )
                    })?;

                context.builder.position_at_end(then_bb);
                then.codegen(context)?;
                if !then.terminates() {
                    context
                        .builder
                        .build_unconditional_branch(merge_bb)
                        .map_err(|_| {
                            CodeGenError::LLVMError(
                                "Failed to generate unconditional branch in LLVM.".to_owned(),
                            )
                        })?;
                }
                context.builder.get_insert_block().unwrap();

                context.builder.position_at_end(else_bb);
                if let Some(e) = else_ {
                    e.codegen(context)?;
                }
                if else_.is_none() || !else_.as_ref().unwrap().terminates() {
                    context
                        .builder
                        .build_unconditional_branch(merge_bb)
                        .map_err(|_| {
                            CodeGenError::LLVMError(
                                "Failed to generate unconditional branch in LLVM.".to_owned(),
                            )
                        })?;
                }
                context.builder.get_insert_block().unwrap();

                context.builder.position_at_end(merge_bb);
                Ok(context.context.i32_type().const_zero().as_any_value_enum())
            }
            sem_tree::Statement::Invocation { target, args } => {
                let func_name = match &**target {
                    sem_tree::Primary::Identifier(name) => name,
                    _ => return Err(CodeGenError::UnsupportedType),
                };
                let func = context
                    .module
                    .get_function(func_name)
                    .ok_or(CodeGenError::SymbolNotFoundInScope(func_name.to_string()))?;
                let mut arg_vals = vec![];
                for arg in args {
                    let arg_val = arg.codegen(context)?;
                    let basic_val: BasicMetadataValueEnum = arg_val.try_into().map_err(|_| {
                        CodeGenError::BuildFailed(
                            "Failed to transform into a basic llvm type.".to_owned(),
                        )
                    })?;
                    arg_vals.push(basic_val);
                }

                let res = context
                    .builder
                    .build_call(func, &arg_vals, "call")
                    .map_err(|_| {
                        CodeGenError::LLVMError(
                            "Failed to generate call statement in LLVM.".to_owned(),
                        )
                    })?;
                Ok(res.as_any_value_enum())
            }
        }
    }
}

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::Body
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        for stmt in self.statements.iter() {
            stmt.codegen(context)?;

            // If this is a return statement, then we don't want to emit more code to make sure we
            // avoid LLVM problems
            if stmt.terminates() {
                break;
            }
        }
        Ok(context.context.i32_type().const_zero().as_any_value_enum())
    }
}
