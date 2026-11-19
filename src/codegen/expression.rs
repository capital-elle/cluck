//! Code generation for routines and routine bodies.

use super::error::CodeGenError;
use super::{codegen_call, codegen_chained_call, CodeGen, CodeGenContext};
use crate::parser::ast;
use crate::semantic::sem_tree;

use inkwell::module::Linkage;
use inkwell::values::{AnyValue, AnyValueEnum};
use inkwell::AddressSpace;

impl<'ctx> CodeGen<'ctx> for sem_tree::TypedExpression {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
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
                        let casted_val = context.builder.build_signed_int_to_float(
                            exp_val.into_int_value(),
                            context.context.f64_type(),
                            "cast_to_float",
                        )?;
                        casted_val.as_any_value_enum()
                    }
                    _ => return Err(CodeGenError::UnsupportedType),
                };
                Ok(casted_val)
            }
            sem_tree::Expression::RuntimeWord(exp) => codegen_runtime_word(exp, context),
        }
    }
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Primary {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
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
                    .const_int(char_to_byte(char::from(ch.0))?.into(), false)
                    .as_any_value_enum();
                Ok(v)
            }
            sem_tree::Primary::StringLiteral(str) => {
                let bytes = str
                    .0
                    .iter()
                    .map(|&b| char_to_byte(char::from(b)))
                    .collect::<Result<Vec<_>, _>>()?;
                let value = context.context.const_string(&bytes, true);
                let global = context.module.add_global(
                    value.get_type(),
                    Some(AddressSpace::default()),
                    &context.get_name("str"),
                );
                global.set_linkage(Linkage::Private);
                global.set_unnamed_addr(true);
                global.set_constant(true);
                global.set_alignment(1);
                global.set_initializer(&value);
                Ok(global.as_pointer_value().as_any_value_enum())
            }
            sem_tree::Primary::Identifier(var_name) => {
                let var_load = context.load_for_symbol(var_name)?;
                Ok(var_load.as_any_value_enum())
            }
            sem_tree::Primary::Invocation { target, args } => {
                Ok(codegen_call(target, args, context)?.as_any_value_enum())
            }
            sem_tree::Primary::ChainedCall {
                target,
                first,
                rest,
            } => codegen_chained_call(target, first, rest, context),
            sem_tree::Primary::ArrayConstructor { .. } => Err(CodeGenError::BuildFailed(
                "array constructor reached codegen without being desugared".to_owned(),
            )),
        }
    }
}

/// Convert a char from a literal to the byte it stands for. The lexer stores each byte as the char
/// with the same code point, so anything above U+00FF means an earlier stage broke that rule.
fn char_to_byte(ch: char) -> Result<u8, CodeGenError> {
    u8::try_from(ch)
        .map_err(|_| CodeGenError::BuildFailed(format!("char literal {ch:?} is not a byte")))
}

/// Encode a value as the i64 word that the runtime's generic array functions take. See
/// `semantic::desugar` for the encoding of each type.
fn codegen_runtime_word<'ctx>(
    exp: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let val = exp.codegen(context)?;
    let word_type = context.context.i64_type();
    let word = match exp.typ {
        // The zero-extension is a no-op for i64 values, including a call to a proc with no
        // returns, which is typed Null but lowers to i64.
        sem_tree::TypeSpec::Int
        | sem_tree::TypeSpec::Bool
        | sem_tree::TypeSpec::Null
        | sem_tree::TypeSpec::Char => context
            .builder
            .build_int_z_extend_or_bit_cast(val.into_int_value(), word_type, "word")?
            .as_any_value_enum(),
        sem_tree::TypeSpec::Real => context
            .builder
            .build_bit_cast(val.into_float_value(), word_type, "word")?
            .as_any_value_enum(),
        sem_tree::TypeSpec::String | sem_tree::TypeSpec::Array(_) => context
            .builder
            .build_ptr_to_int(val.into_pointer_value(), word_type, "word")?
            .as_any_value_enum(),
    };
    Ok(word)
}

fn codegen_unary_op<'ctx>(
    op: &ast::UnaryOp,
    exp: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    match exp.typ {
        sem_tree::TypeSpec::Int | sem_tree::TypeSpec::Bool => {
            codegen_int_unary_op(exp, context, op)
        }
        sem_tree::TypeSpec::Real => codegen_real_unary_op(exp, context, op),
        _ => Err(CodeGenError::UnsupportedType),
    }
}

fn codegen_int_unary_op<'ctx>(
    exp: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
    op: &ast::UnaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let exp_val = exp.codegen(context)?.into_int_value();
    match op {
        ast::UnaryOp::Negate => {
            if exp.typ == sem_tree::TypeSpec::Int {
                let zero = context.context.i64_type().const_int(0, false);
                let res = context.builder.build_int_sub(zero, exp_val, "negate")?;
                Ok(res.as_any_value_enum())
            } else {
                Err(CodeGenError::UnsupportedType)
            }
        }
        ast::UnaryOp::Not => {
            if matches!(exp.typ, sem_tree::TypeSpec::Int | sem_tree::TypeSpec::Bool) {
                let res = context.builder.build_not(exp_val, "not")?;
                Ok(res.as_any_value_enum())
            } else {
                Err(CodeGenError::UnsupportedType)
            }
        }
    }
}

fn codegen_real_unary_op<'ctx>(
    exp: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
    op: &ast::UnaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let exp_val = exp.codegen(context)?.into_float_value();
    match op {
        ast::UnaryOp::Negate => {
            if exp.typ == sem_tree::TypeSpec::Int {
                let zero = context.context.f64_type().const_float(0.0);
                let res = context
                    .builder
                    .build_float_sub(zero, exp_val, "negate_fl")?;
                Ok(res.as_any_value_enum())
            } else {
                Err(CodeGenError::UnsupportedType)
            }
        }
        _ => Err(CodeGenError::UnsupportedType),
    }
}

fn codegen_binary_op<'ctx>(
    op: &ast::BinaryOp,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    match lhs.typ {
        sem_tree::TypeSpec::Int => codegen_int_binary_op(context, lhs, rhs, op),
        sem_tree::TypeSpec::Real => codegen_real_binary_op(context, lhs, rhs, op),
        sem_tree::TypeSpec::Bool => codegen_bool_binary_op(context, lhs, rhs, op),
        _ => Err(CodeGenError::UnsupportedType),
    }
}

fn codegen_int_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let lhs_val = lhs.codegen(context)?.into_int_value();
    let rhs_val = rhs.codegen(context)?.into_int_value();
    match op {
        ast::BinaryOp::Add => {
            let res = context.builder.build_int_add(lhs_val, rhs_val, "add")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Sub => {
            let res = context.builder.build_int_sub(lhs_val, rhs_val, "sub")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Mul => {
            let res = context.builder.build_int_mul(lhs_val, rhs_val, "mul")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Div => {
            let res = context
                .builder
                .build_int_signed_div(lhs_val, rhs_val, "div")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Remainder => {
            let res = context
                .builder
                .build_int_signed_rem(lhs_val, rhs_val, "rem")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Pow => Err(CodeGenError::Unimplemented),
        ast::BinaryOp::Equals
        | ast::BinaryOp::LessThan
        | ast::BinaryOp::GreaterThan
        | ast::BinaryOp::NotEquals
        | ast::BinaryOp::GreaterThanOrEqual
        | ast::BinaryOp::LessThanOrEqual => {
            let res = context.builder.build_int_compare(
                int_predicate_from_binary_op(op)?,
                lhs_val,
                rhs_val,
                op.to_name(),
            )?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::NotLessThan
        | ast::BinaryOp::NotGreaterThan
        | ast::BinaryOp::NotLessThanOrEqual
        | ast::BinaryOp::NotGreaterThanOrEqual => {
            let base = context.builder.build_int_compare(
                int_predicate_for_negated_binary_op(op)?,
                lhs_val,
                rhs_val,
                op.to_name(),
            )?;
            let res = context.builder.build_not(base, "not")?;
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

fn codegen_real_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let lhs_val = lhs.codegen(context)?.into_float_value();
    let rhs_val = rhs.codegen(context)?.into_float_value();
    match op {
        ast::BinaryOp::Add => {
            let res = context.builder.build_float_add(lhs_val, rhs_val, "add")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Sub => {
            let res = context.builder.build_float_sub(lhs_val, rhs_val, "sub")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Mul => {
            let res = context.builder.build_float_mul(lhs_val, rhs_val, "mul")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Div => {
            let res = context.builder.build_float_div(lhs_val, rhs_val, "div")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Remainder => {
            let res = context.builder.build_float_rem(lhs_val, rhs_val, "rem")?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::Pow => Err(CodeGenError::Unimplemented),
        ast::BinaryOp::Equals
        | ast::BinaryOp::LessThan
        | ast::BinaryOp::GreaterThan
        | ast::BinaryOp::NotEquals
        | ast::BinaryOp::LessThanOrEqual
        | ast::BinaryOp::GreaterThanOrEqual => {
            let res = context.builder.build_float_compare(
                float_predicate_from_binary_op(op)?,
                lhs_val,
                rhs_val,
                op.to_name(),
            )?;
            Ok(res.as_any_value_enum())
        }
        ast::BinaryOp::NotLessThan
        | ast::BinaryOp::NotGreaterThan
        | ast::BinaryOp::NotLessThanOrEqual
        | ast::BinaryOp::NotGreaterThanOrEqual => {
            let base = context.builder.build_float_compare(
                float_predicate_for_negated_binary_op(op)?,
                lhs_val,
                rhs_val,
                op.to_name(),
            )?;
            let res = context.builder.build_not(base, "not")?;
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

fn codegen_bool_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if op == &ast::BinaryOp::Cand || op == &ast::BinaryOp::Cor {
        return codegen_bool_short_op(context, lhs, rhs, op);
    }
    let lhs_val = lhs.codegen(context)?.into_int_value();
    let rhs_val = rhs.codegen(context)?.into_int_value();
    let res = match *op {
        ast::BinaryOp::And => context.builder.build_and(lhs_val, rhs_val, op.to_name())?,
        ast::BinaryOp::Or => context.builder.build_or(lhs_val, rhs_val, op.to_name())?,
        _ => return Err(CodeGenError::UnsupportedType),
    };
    Ok(res.as_any_value_enum())
}

fn codegen_bool_short_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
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
        .build_conditional_branch(lhs_val, true_bb, false_bb)?;

    context.builder.position_at_end(true_bb);
    let mut rhs_val = None;
    let mut rhs_bb = None;
    if op == &ast::BinaryOp::Cor {
        context.builder.build_unconditional_branch(merge_bb)?;
    } else {
        rhs_val = Some(rhs.codegen(context)?.into_int_value());
        rhs_bb = context.builder.get_insert_block();
        context.builder.build_unconditional_branch(merge_bb)?;
    }

    context.builder.position_at_end(false_bb);
    if op == &ast::BinaryOp::Cand {
        context.builder.build_unconditional_branch(merge_bb)?;
    } else {
        rhs_val = Some(rhs.codegen(context)?.into_int_value());
        rhs_bb = context.builder.get_insert_block();
        context.builder.build_unconditional_branch(merge_bb)?;
    }

    context.builder.position_at_end(merge_bb);
    let res = if op == &ast::BinaryOp::Cand {
        let phi = context
            .builder
            .build_phi(context.context.bool_type(), "and_res")?;
        phi.add_incoming(&[
            (&rhs_val.unwrap(), rhs_bb.unwrap()),
            (&context.context.bool_type().const_zero(), false_bb),
        ]);
        phi.as_any_value_enum()
    } else {
        let phi = context
            .builder
            .build_phi(context.context.bool_type(), "or_res")?;
        phi.add_incoming(&[
            (&context.context.bool_type().const_int(1, false), true_bb),
            (&rhs_val.unwrap(), rhs_bb.unwrap()),
        ]);
        phi.as_any_value_enum()
    };

    Ok(res)
}
