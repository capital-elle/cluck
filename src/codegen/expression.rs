//! Code generation for routines and routine bodies.

use super::error::CodeGenError;
use super::{CodeGen, CodeGenContext};
use crate::parser::ast;
use crate::semantic::sem_tree;

use inkwell::values::{AnyValue, AnyValueEnum, BasicMetadataValueEnum};

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::TypedExpression
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        let inner = &self.exp;
        match inner {
            sem_tree::Expression::Primary(p) => p.codegen(context),
            sem_tree::Expression::UnaryExp { op, exp } => codegen_unary_op(op, exp, context),
            sem_tree::Expression::BinaryExp { op, left, right } => {
                codegen_binary_op(op, left, right, context)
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
                            .map_err(|_| {
                                CodeGenError::LLVMError(
                                    "Failed to generate cast statement in LLVM.".to_owned(),
                                )
                            })?;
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
                let v = u64::from(*b);
                Ok(context
                    .context
                    .bool_type()
                    .const_int(v, false)
                    .as_any_value_enum())
            }
            sem_tree::Primary::CharLiteral(ch) => {
                let v = context
                    .context
                    .i8_type()
                    .const_int(*ch as u64, false)
                    .as_any_value_enum();
                Ok(v)
            }
            sem_tree::Primary::StringLiteral(str) => {
                let v = context
                    .builder
                    .build_global_string_ptr(str, &context.get_name("str"))
                    .map_err(|_| {
                        CodeGenError::LLVMError("Failed to generate string in LLVM.".to_owned())
                    })?;
                Ok(v.as_any_value_enum())
            }
            sem_tree::Primary::Identifier(var_name) => {
                let var_load = context.load_for_symbol(var_name)?;
                Ok(var_load.as_any_value_enum())
            }
            sem_tree::Primary::Invocation { target, args } => {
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
                    .map_err(|_| {
                        CodeGenError::LLVMError(
                            "Failed to generate negate statement in LLVM.".to_owned(),
                        )
                    })?;
                Ok(res.as_any_value_enum())
            } else {
                Err(CodeGenError::UnsupportedType)
            }
        }
        ast::UnaryOp::Not => {
            if exp.typ == sem_tree::TypeSpec::Int {
                let res = context.builder.build_not(exp_val, "not").map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate not statement in LLVM.".to_owned())
                })?;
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
                    .map_err(|_| {
                        CodeGenError::LLVMError(
                            "Failed to generate negate statement in LLVM.".to_owned(),
                        )
                    })?;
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
        sem_tree::TypeSpec::Int => codegen_int_binary_op(context, lhs, rhs, op),
        sem_tree::TypeSpec::Real => codegen_real_binary_op(context, lhs, rhs, op),
        sem_tree::TypeSpec::Bool => codegen_bool_binary_op(context, lhs, rhs, op),
        _ => Err(CodeGenError::UnsupportedType),
    }
}

fn codegen_int_binary_op<'ctx, 'ir>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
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
                .map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate add statement in LLVM.".to_owned())
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Sub => {
            let res = context
                .builder
                .build_int_sub(lhs_val, rhs_val, "sub")
                .map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate sub statement in LLVM.".to_owned())
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Mul => {
            let res = context
                .builder
                .build_int_mul(lhs_val, rhs_val, "mul")
                .map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate mul statement in LLVM.".to_owned())
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Div => {
            let res = context
                .builder
                .build_int_signed_div(lhs_val, rhs_val, "div")
                .map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate div statement in LLVM.".to_owned())
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Remainder => {
            let res = context
                .builder
                .build_int_signed_rem(lhs_val, rhs_val, "rem")
                .map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate remainder statement in LLVM.".to_owned(),
                    )
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Pow => Err(CodeGenError::Unimplemented),
        ast::BinaryOp::Equals
        | ast::BinaryOp::LessThan
        | ast::BinaryOp::GreaterThan
        | ast::BinaryOp::NotEquals
        | ast::BinaryOp::GreaterThanOrEqual
        | ast::BinaryOp::LessThanOrEqual => {
            let res = context
                .builder
                .build_int_compare(
                    int_predicate_from_binary_op(op)?,
                    lhs_val,
                    rhs_val,
                    &op.to_name(),
                )
                .map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate boolean statement in LLVM.".to_owned(),
                    )
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::NotLessThan
        | ast::BinaryOp::NotGreaterThan
        | ast::BinaryOp::NotLessThanOrEqual
        | ast::BinaryOp::NotGreaterThanOrEqual => {
            let base = context
                .builder
                .build_int_compare(
                    int_predicate_for_negated_binary_op(op)?,
                    lhs_val,
                    rhs_val,
                    &op.to_name(),
                )
                .map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate boolean statement in LLVM.".to_owned(),
                    )
                })?;
            let res = context.builder.build_not(base, "not").map_err(|_| {
                CodeGenError::LLVMError("Failed to generate not statement in LLVM.".to_owned())
            })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Cand | ast::BinaryOp::Cor => {
            Err(CodeGenError::UnsupportedType)
        }
    }
}

fn int_predicate_from_binary_op(op: &ast::BinaryOp) -> Result<inkwell::IntPredicate, CodeGenError> {
    match op {
        ast::BinaryOp::Equals => Ok(inkwell::IntPredicate::EQ),
        ast::BinaryOp::NotEquals => Ok(inkwell::IntPredicate::NE),
        ast::BinaryOp::LessThan => Ok(inkwell::IntPredicate::SLT),
        ast::BinaryOp::GreaterThan => Ok(inkwell::IntPredicate::SGT),
        ast::BinaryOp::LessThanOrEqual => Ok(inkwell::IntPredicate::SLE),
        ast::BinaryOp::GreaterThanOrEqual => Ok(inkwell::IntPredicate::SGE),
        _ => Err(CodeGenError::InvalidOperator(format!(
            "{:?} is not a valid int comparison operator",
            op
        ))),
    }
}

fn int_predicate_for_negated_binary_op(
    op: &ast::BinaryOp,
) -> Result<inkwell::IntPredicate, CodeGenError> {
    match op {
        ast::BinaryOp::NotLessThan => Ok(inkwell::IntPredicate::SLT),
        ast::BinaryOp::NotGreaterThan => Ok(inkwell::IntPredicate::SGT),
        ast::BinaryOp::NotLessThanOrEqual => Ok(inkwell::IntPredicate::SLE),
        ast::BinaryOp::NotGreaterThanOrEqual => Ok(inkwell::IntPredicate::SGE),
        _ => Err(CodeGenError::InvalidOperator(format!(
            "{:?} is not a valid negated int comparison operator",
            op
        ))),
    }
}

fn codegen_real_binary_op<'ctx, 'ir>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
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
                .map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate add statement in LLVM.".to_owned())
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Sub => {
            let res = context
                .builder
                .build_float_sub(lhs_val, rhs_val, "sub")
                .map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate sub statement in LLVM.".to_owned())
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Mul => {
            let res = context
                .builder
                .build_float_mul(lhs_val, rhs_val, "mul")
                .map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate mul statement in LLVM.".to_owned())
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Div => {
            let res = context
                .builder
                .build_float_div(lhs_val, rhs_val, "div")
                .map_err(|_| {
                    CodeGenError::LLVMError("Failed to generate div statement in LLVM.".to_owned())
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Remainder => {
            let res = context
                .builder
                .build_float_rem(lhs_val, rhs_val, "rem")
                .map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate remainder statement in LLVM.".to_owned(),
                    )
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Pow => Err(CodeGenError::Unimplemented),
        ast::BinaryOp::Equals
        | ast::BinaryOp::LessThan
        | ast::BinaryOp::GreaterThan
        | ast::BinaryOp::NotEquals
        | ast::BinaryOp::LessThanOrEqual
        | ast::BinaryOp::GreaterThanOrEqual => {
            let res = context
                .builder
                .build_float_compare(
                    float_predicate_from_binary_op(op)?,
                    lhs_val,
                    rhs_val,
                    &op.to_name(),
                )
                .map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate boolean statement in LLVM.".to_owned(),
                    )
                })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::NotLessThan
        | ast::BinaryOp::NotGreaterThan
        | ast::BinaryOp::NotLessThanOrEqual
        | ast::BinaryOp::NotGreaterThanOrEqual => {
            let base = context
                .builder
                .build_float_compare(
                    float_predicate_for_negated_binary_op(op)?,
                    lhs_val,
                    rhs_val,
                    &op.to_name(),
                )
                .map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate boolean statement in LLVM.".to_owned(),
                    )
                })?;
            let res = context.builder.build_not(base, "not").map_err(|_| {
                CodeGenError::LLVMError("Failed to generate not statement in LLVM.".to_owned())
            })?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Cand | ast::BinaryOp::Cor => {
            Err(CodeGenError::UnsupportedType)
        }
    }
}

fn float_predicate_from_binary_op(
    op: &ast::BinaryOp,
) -> Result<inkwell::FloatPredicate, CodeGenError> {
    match op {
        ast::BinaryOp::Equals => Ok(inkwell::FloatPredicate::OEQ),
        ast::BinaryOp::NotEquals => Ok(inkwell::FloatPredicate::ONE),
        ast::BinaryOp::LessThan => Ok(inkwell::FloatPredicate::OLT),
        ast::BinaryOp::GreaterThan => Ok(inkwell::FloatPredicate::OGT),
        ast::BinaryOp::LessThanOrEqual => Ok(inkwell::FloatPredicate::OLE),
        ast::BinaryOp::GreaterThanOrEqual => Ok(inkwell::FloatPredicate::OGE),
        _ => Err(CodeGenError::InvalidOperator(format!(
            "{:?} is not a valid float comparison operator",
            op
        ))),
    }
}

fn float_predicate_for_negated_binary_op(
    op: &ast::BinaryOp,
) -> Result<inkwell::FloatPredicate, CodeGenError> {
    match op {
        ast::BinaryOp::NotLessThan => Ok(inkwell::FloatPredicate::OLT),
        ast::BinaryOp::NotGreaterThan => Ok(inkwell::FloatPredicate::OGT),
        ast::BinaryOp::NotLessThanOrEqual => Ok(inkwell::FloatPredicate::OLE),
        ast::BinaryOp::NotGreaterThanOrEqual => Ok(inkwell::FloatPredicate::OGE),
        _ => Err(CodeGenError::InvalidOperator(format!(
            "{:?} is not a valid negated float comparison operator",
            op
        ))),
    }
}

fn codegen_bool_binary_op<'ctx, 'ir>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    if op == &ast::BinaryOp::Cand || op == &ast::BinaryOp::Cor {
        return codegen_bool_short_op(context, lhs, rhs, op);
    }
    let lhs_val = lhs.codegen(context)?.into_int_value();
    let rhs_val = rhs.codegen(context)?.into_int_value();
    let res = match *op {
        ast::BinaryOp::And => context
            .builder
            .build_and(lhs_val, rhs_val, &op.to_name())
            .map_err(|_| {
                CodeGenError::LLVMError("Failed to generate and statement in LLVM.".to_owned())
            })?,
        ast::BinaryOp::Or => context
            .builder
            .build_or(lhs_val, rhs_val, &op.to_name())
            .map_err(|_| {
                CodeGenError::LLVMError("Failed to generate or statement in LLVM.".to_owned())
            })?,
        _ => return Err(CodeGenError::UnsupportedType),
    };
    Ok(res.as_any_value_enum())
}

fn codegen_bool_short_op<'ctx, 'ir>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ir>, CodeGenError>
where
    'ctx: 'ir,
{
    let lhs_val = lhs.codegen(context)?.into_int_value();

    let my_function = context
        .builder
        .get_insert_block()
        .unwrap()
        .get_parent()
        .unwrap();

    let true_bb = context.context.append_basic_block(my_function, "true");
    let false_bb = context.context.append_basic_block(my_function, "false");
    let merge_bb = context.context.append_basic_block(my_function, "merge");

    context
        .builder
        .build_conditional_branch(lhs_val, true_bb, false_bb)
        .map_err(|_| {
            CodeGenError::LLVMError("Failed to generate conditional branch in LLVM.".to_owned())
        })?;

    context.builder.position_at_end(true_bb);
    let mut rhs_val = None;
    if op == &ast::BinaryOp::Cor {
        context
            .builder
            .build_unconditional_branch(merge_bb)
            .map_err(|_| {
                CodeGenError::LLVMError(
                    "Failed to generate unconditional branch in LLVM.".to_owned(),
                )
            })?;
    } else {
        rhs_val = Some(rhs.codegen(context)?.into_int_value());
        context
            .builder
            .build_unconditional_branch(merge_bb)
            .map_err(|_| {
                CodeGenError::LLVMError(
                    "Failed to generate unconditional branch in LLVM.".to_owned(),
                )
            })?;
    }

    context.builder.position_at_end(false_bb);
    if op == &ast::BinaryOp::Cand {
        context
            .builder
            .build_unconditional_branch(merge_bb)
            .map_err(|_| {
                CodeGenError::LLVMError(
                    "Failed to generate unconditional branch in LLVM.".to_owned(),
                )
            })?;
    } else {
        rhs_val = Some(rhs.codegen(context)?.into_int_value());
        context
            .builder
            .build_unconditional_branch(merge_bb)
            .map_err(|_| {
                CodeGenError::LLVMError(
                    "Failed to generate unconditional branch in LLVM.".to_owned(),
                )
            })?;
    }

    context.builder.position_at_end(merge_bb);
    let res = if op == &ast::BinaryOp::Cand {
        let phi = context
            .builder
            .build_phi(context.context.bool_type(), "and_res")
            .map_err(|_| CodeGenError::LLVMError("Failed to generate phi in LLVM.".to_owned()))?;
        phi.add_incoming(&[
            (&rhs_val.unwrap(), true_bb),
            (&context.context.bool_type().const_zero(), false_bb),
        ]);
        phi.as_any_value_enum()
    } else {
        let phi = context
            .builder
            .build_phi(context.context.bool_type(), "or_res")
            .map_err(|_| CodeGenError::LLVMError("Failed to generate phi in LLVM.".to_owned()))?;
        phi.add_incoming(&[
            (&context.context.bool_type().const_int(1, false), true_bb),
            (&rhs_val.unwrap(), false_bb),
        ]);
        phi.as_any_value_enum()
    };

    Ok(res)
}
