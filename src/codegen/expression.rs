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
            ast::Expression::UnaryExp { op, exp } => codegen_unary_op(op, exp, context),
            ast::Expression::BinaryExp { op, left, right } => {
                codegen_binary_op(op, left, right, context)
            }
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
            ast::Primary::Nil => Ok(context.context.bool_type().const_zero().as_any_value_enum()),
            ast::Primary::True => Ok(context
                .context
                .bool_type()
                .const_int(1, false)
                .as_any_value_enum()),
            ast::Primary::False => Ok(context.context.bool_type().const_zero().as_any_value_enum()),
            ast::Primary::Identifier(var_name) => {
                let var_loc = context
                    .get_symbol(var_name)
                    .ok_or(CodeGenError::SymbolNotFoundInScope(var_name.to_string()))?;

                let var_val = context
                    .builder
                    .build_load(context.context.i64_type(), var_loc, var_name)
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to build load instruction".to_owned(),
                    )))?;
                Ok(var_val.as_any_value_enum())
            }
        }
    }
}

fn codegen_unary_op<'ctx, 'ir>(
    op: &ast::UnaryOp,
    exp: &ast::Expression,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    let exp_val = exp.codegen(context)?.into_int_value();
    match op {
        ast::UnaryOp::Negate => {
            let zero = context.context.i64_type().const_int(0, false);
            let res = context
                .builder
                .build_int_sub(zero, exp_val, "negate")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate negate statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::UnaryOp::Not => todo!(),
    }
}

fn codegen_binary_op<'ctx, 'ir>(
    op: &ast::BinaryOp,
    lhs: &ast::Expression,
    rhs: &ast::Expression,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    let lhs_val = lhs.codegen(context)?.into_int_value();
    let rhs_val = rhs.codegen(context)?.into_int_value();
    match op {
        ast::BinaryOp::Add => {
            let res = context
                .builder
                .build_int_add(lhs_val, rhs_val, "add")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate add statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Sub => {
            let res = context
                .builder
                .build_int_sub(lhs_val, rhs_val, "sub")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate sub statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Mul => {
            let res = context
                .builder
                .build_int_mul(lhs_val, rhs_val, "mul")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate mul statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Div => {
            let res = context
                .builder
                .build_int_signed_div(lhs_val, rhs_val, "div")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate div statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Remainder => {
            let res = context
                .builder
                .build_int_signed_rem(lhs_val, rhs_val, "rem")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate remainder statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Pow => todo!(),
    }
}
