use super::error::CodeGenError;
use super::{CodeGen, CodeGenContext};
use crate::parser::ast;
use crate::semantic::sem_tree;

use inkwell::values::{AnyValue, AnyValueEnum};

/// Code generation for routines and routine bodies.

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::TypedExpression
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        let inner = &self.exp;
        match inner {
            sem_tree::Expression::Primary(p) => p.codegen(context),
            sem_tree::Expression::UnaryExp { op, exp } => codegen_unary_op(&op, &exp, context),
            sem_tree::Expression::BinaryExp { op, left, right } => {
                codegen_binary_op(&op, &left, &right, context)
            }
            sem_tree::Expression::Cast { typ, exp } => {
                let exp_val = exp.codegen(context)?;
                let casted_val = match typ {
                    sem_tree::TypeSpec::Real => {
                        let casted_val = context
                            .builder
                            .build_signed_int_to_float(
                                exp_val.into_int_value(),
                                context.context.f64_type(),
                                "cast_to_float",
                            )
                            .or(Err(CodeGenError::LLVMError(
                                "Failed to generate cast statement in LLVM.".to_owned(),
                            )))?;
                        casted_val.as_any_value_enum()
                    }
                    _ => return Err(CodeGenError::UnsupportedType),
                };
                Ok(casted_val)
            }
        }
    }
}

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::Primary
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        match self {
            sem_tree::Primary::IntLiteral(i) => {
                let v = context
                    .context
                    .i64_type()
                    .const_int(*i as u64, false)
                    .as_any_value_enum();
                Ok(v.as_any_value_enum())
            }
            sem_tree::Primary::RealLiteral(r) => {
                let v = context
                    .context
                    .f64_type()
                    .const_float(*r)
                    .as_any_value_enum();
                Ok(v.as_any_value_enum())
            }
            sem_tree::Primary::Nil => {
                Ok(context.context.bool_type().const_zero().as_any_value_enum())
            }
            sem_tree::Primary::BoolLiteral(b) => {
                let mut v = 0;
                if *b {
                    v = 1;
                }
                Ok(context
                    .context
                    .bool_type()
                    .const_int(v, false)
                    .as_any_value_enum())
            }
            sem_tree::Primary::Identifier(var_name) => {
                let var_load = context.load_for_symbol(var_name)?;
                Ok(var_load.as_any_value_enum())
            }
        }
    }
}

fn codegen_unary_op<'ctx, 'ir>(
    op: &ast::UnaryOp,
    exp: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    match exp.typ {
        sem_tree::TypeSpec::Int => codegen_int_unary_op(exp, context, op),
        sem_tree::TypeSpec::Real => codegen_real_unary_op(exp, context, op),
        _ => Err(CodeGenError::UnsupportedType),
    }
}

fn codegen_int_unary_op<'ctx, 'ir>(
    exp: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
    op: &ast::UnaryOp,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    let exp_val = exp.codegen(context)?.into_int_value();
    match op {
        ast::UnaryOp::Negate => {
            if exp.typ == sem_tree::TypeSpec::Int {
                let zero = context.context.i64_type().const_int(0, false);
                let res = context
                    .builder
                    .build_int_sub(zero, exp_val, "negate")
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to generate negate statement in LLVM.".to_owned(),
                    )))?;
                Ok(res.as_any_value_enum())
            } else {
                Err(CodeGenError::UnsupportedType)
            }
        }
        ast::UnaryOp::Not => {
            if exp.typ == sem_tree::TypeSpec::Int {
                let res =
                    context
                        .builder
                        .build_not(exp_val, "not")
                        .or(Err(CodeGenError::LLVMError(
                            "Failed to generate not statement in LLVM.".to_owned(),
                        )))?;
                Ok(res.as_any_value_enum())
            } else {
                Err(CodeGenError::UnsupportedType)
            }
        }
    }
}

fn codegen_real_unary_op<'ctx, 'ir>(
    exp: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
    op: &ast::UnaryOp,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    let exp_val = exp.codegen(context)?.into_float_value();
    match op {
        ast::UnaryOp::Negate => {
            if exp.typ == sem_tree::TypeSpec::Int {
                let zero = context.context.f64_type().const_float(0.0);
                let res = context
                    .builder
                    .build_float_sub(zero, exp_val, "negate_fl")
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to generate negate statement in LLVM.".to_owned(),
                    )))?;
                Ok(res.as_any_value_enum())
            } else {
                Err(CodeGenError::UnsupportedType)
            }
        }
        _ => Err(CodeGenError::UnsupportedType),
    }
}

fn codegen_binary_op<'ctx, 'ir>(
    op: &ast::BinaryOp,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    match lhs.typ {
        sem_tree::TypeSpec::Int => codegen_int_binary_op(lhs, context, rhs, op),
        sem_tree::TypeSpec::Real => codegen_real_binary_op(lhs, context, rhs, op),
        _ => Err(CodeGenError::UnsupportedType),
    }
}

fn codegen_int_binary_op<'ctx, 'ir>(
    lhs: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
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
        ast::BinaryOp::Equals => {
            let res = context
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, lhs_val, rhs_val, "equals")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate equals statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::LessThan => {
            let res = context
                .builder
                .build_int_compare(inkwell::IntPredicate::SLT, lhs_val, rhs_val, "less_than")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate equals statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::GreaterThan => {
            let res = context
                .builder
                .build_int_compare(inkwell::IntPredicate::SGT, lhs_val, rhs_val, "greater_than")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate equals statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::NotEquals => todo!(),
        ast::BinaryOp::LessThanOrEqual => todo!(),
        ast::BinaryOp::GreaterThanOrEqual => todo!(),
        ast::BinaryOp::NotLessThan => todo!(),
        ast::BinaryOp::NotGreaterThan => todo!(),
        ast::BinaryOp::NotLessThanOrEqual => todo!(),
        ast::BinaryOp::NotGreaterThanOrEqual => todo!(),
    }
}

fn codegen_real_binary_op<'ctx, 'ir>(
    lhs: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    let lhs_val = lhs.codegen(context)?.into_float_value();
    let rhs_val = rhs.codegen(context)?.into_float_value();
    match op {
        ast::BinaryOp::Add => {
            let res = context
                .builder
                .build_float_add(lhs_val, rhs_val, "add")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate add statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Sub => {
            let res = context
                .builder
                .build_float_sub(lhs_val, rhs_val, "sub")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate sub statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Mul => {
            let res = context
                .builder
                .build_float_mul(lhs_val, rhs_val, "mul")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate mul statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Div => {
            let res = context
                .builder
                .build_float_div(lhs_val, rhs_val, "div")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate div statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Remainder => {
            let res = context
                .builder
                .build_float_rem(lhs_val, rhs_val, "rem")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate remainder statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Pow => todo!(),
        ast::BinaryOp::Equals => {
            let res = context
                .builder
                .build_float_compare(inkwell::FloatPredicate::OEQ, lhs_val, rhs_val, "equals")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate equals statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::LessThan => {
            let res = context
                .builder
                .build_float_compare(inkwell::FloatPredicate::OLT, lhs_val, rhs_val, "less_than")
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate equals statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::GreaterThan => {
            let res = context
                .builder
                .build_float_compare(
                    inkwell::FloatPredicate::OGT,
                    lhs_val,
                    rhs_val,
                    "greater_than",
                )
                .or(Err(CodeGenError::LLVMError(
                    "Failed to generate equals statement in LLVM.".to_owned(),
                )))?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::NotEquals => todo!(),
        ast::BinaryOp::LessThanOrEqual => todo!(),
        ast::BinaryOp::GreaterThanOrEqual => todo!(),
        ast::BinaryOp::NotLessThan => todo!(),
        ast::BinaryOp::NotGreaterThan => todo!(),
        ast::BinaryOp::NotLessThanOrEqual => todo!(),
        ast::BinaryOp::NotGreaterThanOrEqual => todo!(),
    }
}
