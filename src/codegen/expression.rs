//! Code generation for expressions: literals, variables, calls and operators.

use super::bool_ops::emit_bool_op;
use super::builtin::{codegen_builtin_call, codegen_builtin_chain, emit_builtin};
use super::error::CodeGenError;
use super::int_ops::emit_int_op;
use super::null_ops::emit_null_op;
use super::real_ops::emit_real_op;
use super::{codegen_call, CodeGen, CodeGenContext};
use crate::parser::ast;
use crate::semantic::builtins::{self, BoolOp, IntOp, NullOp, RealOp};
use crate::semantic::sem_tree;

use inkwell::basic_block::BasicBlock;
use inkwell::module::Linkage;
use inkwell::values::{AnyValue, AnyValueEnum, IntValue};
use inkwell::AddressSpace;
use inkwell::{FloatPredicate, IntPredicate};

impl<'ctx> CodeGen<'ctx> for sem_tree::TypedExpression {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        match &self.exp {
            sem_tree::Expression::Primary(p) => p.codegen(context),
            sem_tree::Expression::UnaryExp { op, exp } => codegen_unary_op(op, exp, context),
            sem_tree::Expression::BinaryExp { op, left, right } => {
                codegen_binary_op(op, left, right, context)
            }
        }
    }
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Primary {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        match self {
            sem_tree::Primary::IntLiteral(i) => Ok(context
                .context
                .i64_type()
                .const_int(*i as u64, false)
                .as_any_value_enum()),
            sem_tree::Primary::RealLiteral(r) => Ok(context
                .context
                .f64_type()
                .const_float(*r)
                .as_any_value_enum()),
            sem_tree::Primary::Nil => {
                Ok(context.context.bool_type().const_zero().as_any_value_enum())
            }
            sem_tree::Primary::BoolLiteral(b) => Ok(context
                .context
                .bool_type()
                .const_int(u64::from(*b), false)
                .as_any_value_enum()),
            sem_tree::Primary::CharLiteral(ch) => Ok(context
                .context
                .i8_type()
                .const_int(ch.0.into(), false)
                .as_any_value_enum()),
            sem_tree::Primary::StringLiteral(str) => Ok(codegen_string_literal(&str.0, context)),
            sem_tree::Primary::Identifier(var_name) => {
                Ok(context.load_for_symbol(var_name)?.as_any_value_enum())
            }
            sem_tree::Primary::Invocation { target, args } => {
                codegen_call(target, args, Some(1), context)?
                    .into_iter()
                    .next()
                    .map(|result| result.as_any_value_enum())
                    .ok_or_else(|| CodeGenError::BuildFailed("call produced no result".to_owned()))
            }
            sem_tree::Primary::BuiltinCall { op, args } => codegen_builtin_call(op, args, context),
            sem_tree::Primary::ChainedCall { op, first, rest } => {
                codegen_builtin_chain(op, first, rest, context)
            }
            sem_tree::Primary::ArrayConstructor { .. } => Err(CodeGenError::BuildFailed(
                "array constructor reached codegen without being desugared".to_owned(),
            )),
        }
    }
}

/// Emit a string literal as a constant in libcluck's string layout: the size as an `i64`,
/// followed by that many bytes.
pub(super) fn codegen_string_literal<'ctx>(
    bytes: &[u8],
    context: &CodeGenContext<'ctx>,
) -> AnyValueEnum<'ctx> {
    let size = context
        .context
        .i64_type()
        .const_int(bytes.len() as u64, false);
    let value = context.context.const_struct(
        &[
            size.into(),
            context.context.const_string(bytes, false).into(),
        ],
        false,
    );
    let global = context.module.add_global(
        value.get_type(),
        Some(AddressSpace::default()),
        &context.get_name("str"),
    );
    global.set_linkage(Linkage::Private);
    global.set_unnamed_addr(true);
    global.set_constant(true);
    global.set_alignment(8);
    global.set_initializer(&value);
    global.as_pointer_value().as_any_value_enum()
}

fn codegen_unary_op<'ctx>(
    op: &ast::UnaryOp,
    exp: &sem_tree::TypedExpression,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    match (op, &exp.typ) {
        (ast::UnaryOp::Negate, sem_tree::TypeSpec::Int) => {
            emit_int_op(IntOp::Minus, &[exp.codegen(context)?], context)
        }
        (ast::UnaryOp::Negate, sem_tree::TypeSpec::Real) => {
            emit_real_op(RealOp::Minus, &[exp.codegen(context)?], context)
        }
        (ast::UnaryOp::Not, sem_tree::TypeSpec::Bool) => {
            emit_bool_op(BoolOp::Not, &[exp.codegen(context)?], context)
        }
        (ast::UnaryOp::Not, sem_tree::TypeSpec::Int) => {
            let exp_val = exp.codegen(context)?.into_int_value();
            Ok(context
                .builder
                .build_not(exp_val, "not")?
                .as_any_value_enum())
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
        sem_tree::TypeSpec::Char => codegen_char_binary_op(context, lhs, rhs, op),
        sem_tree::TypeSpec::Null => codegen_null_binary_op(context, lhs, rhs, op),
        sem_tree::TypeSpec::String => codegen_string_binary_op(context, lhs, rhs, op),
        _ => Err(CodeGenError::UnsupportedType),
    }
}

/// The relation that a comparison operator tests.
#[derive(Clone, Copy)]
enum Relation {
    Equal,
    NotEqual,
    Less,
    Greater,
    LessOrEqual,
    GreaterOrEqual,
}

impl Relation {
    fn int_predicate(self) -> IntPredicate {
        match self {
            Relation::Equal => IntPredicate::EQ,
            Relation::NotEqual => IntPredicate::NE,
            Relation::Less => IntPredicate::SLT,
            Relation::Greater => IntPredicate::SGT,
            Relation::LessOrEqual => IntPredicate::SLE,
            Relation::GreaterOrEqual => IntPredicate::SGE,
        }
    }

    fn unsigned_predicate(self) -> IntPredicate {
        match self {
            Relation::Equal => IntPredicate::EQ,
            Relation::NotEqual => IntPredicate::NE,
            Relation::Less => IntPredicate::ULT,
            Relation::Greater => IntPredicate::UGT,
            Relation::LessOrEqual => IntPredicate::ULE,
            Relation::GreaterOrEqual => IntPredicate::UGE,
        }
    }

    fn float_predicate(self) -> FloatPredicate {
        match self {
            Relation::Equal => FloatPredicate::OEQ,
            Relation::NotEqual => FloatPredicate::ONE,
            Relation::Less => FloatPredicate::OLT,
            Relation::Greater => FloatPredicate::OGT,
            Relation::LessOrEqual => FloatPredicate::OLE,
            Relation::GreaterOrEqual => FloatPredicate::OGE,
        }
    }
}

/// A comparison operator: the relation it tests, and whether it negates the result.
#[derive(Clone, Copy)]
struct Comparison {
    relation: Relation,
    negated: bool,
}

/// `a ~< b` is `~(a < b)`. It isn't `a >= b`, which is false for reals when an operand is a NaN.
fn comparison(op: &ast::BinaryOp) -> Option<Comparison> {
    let (relation, negated) = match op {
        ast::BinaryOp::Equals => (Relation::Equal, false),
        ast::BinaryOp::NotEquals => (Relation::NotEqual, false),
        ast::BinaryOp::LessThan => (Relation::Less, false),
        ast::BinaryOp::GreaterThan => (Relation::Greater, false),
        ast::BinaryOp::LessThanOrEqual => (Relation::LessOrEqual, false),
        ast::BinaryOp::GreaterThanOrEqual => (Relation::GreaterOrEqual, false),
        ast::BinaryOp::NotLessThan => (Relation::Less, true),
        ast::BinaryOp::NotGreaterThan => (Relation::Greater, true),
        ast::BinaryOp::NotLessThanOrEqual => (Relation::LessOrEqual, true),
        ast::BinaryOp::NotGreaterThanOrEqual => (Relation::GreaterOrEqual, true),
        _ => return None,
    };
    Some(Comparison { relation, negated })
}

fn negate_if<'ctx>(
    negated: bool,
    compared: IntValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let result = if negated {
        context.builder.build_not(compared, "not")?
    } else {
        compared
    };
    Ok(result.as_any_value_enum())
}

fn codegen_int_comparison<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    comparison: Comparison,
    predicate: IntPredicate,
    name: &str,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let lhs_val = lhs.codegen(context)?;
    let rhs_val = rhs.codegen(context)?;
    let compared = context.builder.build_int_compare(
        predicate,
        lhs_val.into_int_value(),
        rhs_val.into_int_value(),
        name,
    )?;
    negate_if(comparison.negated, compared, context)
}

fn codegen_int_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if let Some(comparison) = comparison(op) {
        return codegen_int_comparison(
            context,
            lhs,
            rhs,
            comparison,
            comparison.relation.int_predicate(),
            op.to_name(),
        );
    }
    let int_op = match op {
        ast::BinaryOp::Add => IntOp::Add,
        ast::BinaryOp::Sub => IntOp::Sub,
        ast::BinaryOp::Mul => IntOp::Mul,
        ast::BinaryOp::Div => IntOp::Div,
        ast::BinaryOp::Remainder => IntOp::Mod,
        ast::BinaryOp::Pow => IntOp::Power,
        _ => return Err(CodeGenError::UnsupportedType),
    };
    let args = [lhs.codegen(context)?, rhs.codegen(context)?];
    emit_int_op(int_op, &args, context)
}

fn codegen_char_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let comparison = comparison(op).ok_or(CodeGenError::UnsupportedType)?;
    codegen_int_comparison(
        context,
        lhs,
        rhs,
        comparison,
        comparison.relation.unsigned_predicate(),
        op.to_name(),
    )
}

fn codegen_real_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if let Some(comparison) = comparison(op) {
        let lhs_val = lhs.codegen(context)?;
        let rhs_val = rhs.codegen(context)?;
        let compared = context.builder.build_float_compare(
            comparison.relation.float_predicate(),
            lhs_val.into_float_value(),
            rhs_val.into_float_value(),
            op.to_name(),
        )?;
        return negate_if(comparison.negated, compared, context);
    }
    let real_op = match op {
        ast::BinaryOp::Add => RealOp::Add,
        ast::BinaryOp::Sub => RealOp::Sub,
        ast::BinaryOp::Mul => RealOp::Mul,
        ast::BinaryOp::Div => RealOp::Div,
        ast::BinaryOp::Pow => RealOp::Power,
        // Section 7.4 lists mod among the real operations, but Appendix II, section 4 defines no
        // real$mod. Until operators become type operations, `//` on reals stays unchecked.
        ast::BinaryOp::Remainder => {
            let lhs_val = lhs.codegen(context)?;
            let rhs_val = rhs.codegen(context)?;
            let rem = context.builder.build_float_rem(
                lhs_val.into_float_value(),
                rhs_val.into_float_value(),
                "rem",
            )?;
            return Ok(rem.as_any_value_enum());
        }
        _ => return Err(CodeGenError::UnsupportedType),
    };
    let args = [lhs.codegen(context)?, rhs.codegen(context)?];
    emit_real_op(real_op, &args, context)
}

fn codegen_bool_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if op == &ast::BinaryOp::Cand || op == &ast::BinaryOp::Cor {
        return codegen_short_circuit(context, lhs, rhs, op);
    }
    let (bool_op, negated) = match *op {
        ast::BinaryOp::And => (BoolOp::And, false),
        ast::BinaryOp::Or => (BoolOp::Or, false),
        ast::BinaryOp::Equals => (BoolOp::Equal, false),
        ast::BinaryOp::NotEquals => (BoolOp::Equal, true),
        _ => return Err(CodeGenError::UnsupportedType),
    };
    let args = [lhs.codegen(context)?, rhs.codegen(context)?];
    let result = emit_bool_op(bool_op, &args, context)?.into_int_value();
    negate_if(negated, result, context)
}

fn codegen_null_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let negated = match *op {
        ast::BinaryOp::Equals => false,
        ast::BinaryOp::NotEquals => true,
        _ => return Err(CodeGenError::UnsupportedType),
    };
    let args = [lhs.codegen(context)?, rhs.codegen(context)?];
    let result = emit_null_op(NullOp::Equal, &args, context)?.into_int_value();
    negate_if(negated, result, context)
}

/// A string binary operation calls libcluck. `a || b` is `string$concat(a, b)`, and
/// `a ~= b` is `~string$equal(a, b)`.
fn codegen_string_binary_op<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if *op == ast::BinaryOp::Concat {
        let string_op =
            builtins::lookup(&sem_tree::TypeSpec::String, "concat").ok_or_else(|| {
                CodeGenError::BuildFailed("string$concat is not in the table".to_owned())
            })?;
        let args = [lhs.codegen(context)?, rhs.codegen(context)?];
        return emit_builtin(&string_op, &args, context);
    }
    let comparison = comparison(op).ok_or(CodeGenError::UnsupportedType)?;
    let (name, negated) = match comparison.relation {
        Relation::Equal => ("equal", comparison.negated),
        Relation::NotEqual => ("equal", !comparison.negated),
        Relation::Less => ("lt", comparison.negated),
        Relation::Greater => ("gt", comparison.negated),
        Relation::LessOrEqual => ("le", comparison.negated),
        Relation::GreaterOrEqual => ("ge", comparison.negated),
    };
    let string_op = builtins::lookup(&sem_tree::TypeSpec::String, name)
        .ok_or_else(|| CodeGenError::BuildFailed(format!("string${name} is not in the table")))?;
    let args = [lhs.codegen(context)?, rhs.codegen(context)?];
    let result = emit_builtin(&string_op, &args, context)?.into_int_value();
    negate_if(negated, result, context)
}

/// `cand` and `cor`, which evaluate `rhs` only when `lhs` doesn't decide the result already:
/// `false cand x` is false, and `true cor x` is true.
fn codegen_short_circuit<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let is_cand = match op {
        ast::BinaryOp::Cand => true,
        ast::BinaryOp::Cor => false,
        _ => return Err(CodeGenError::UnsupportedType),
    };
    let lhs_val = lhs.codegen(context)?.into_int_value();

    let function = context.current_function()?;
    let true_bb = context.context.append_basic_block(function, "true");
    let false_bb = context.context.append_basic_block(function, "false");
    let merge_bb = context.context.append_basic_block(function, "merge");
    context
        .builder
        .build_conditional_branch(lhs_val, true_bb, false_bb)?;

    let jump_to_merge = |block| -> Result<(), CodeGenError> {
        context.builder.position_at_end(block);
        context.builder.build_unconditional_branch(merge_bb)?;
        Ok(())
    };
    // `rhs` may emit blocks of its own, so this returns the block it ends in along with its value.
    let emit_rhs_and_jump = |block| -> Result<(IntValue<'ctx>, BasicBlock<'ctx>), CodeGenError> {
        context.builder.position_at_end(block);
        let rhs_val = rhs.codegen(context)?.into_int_value();
        let end_bb = context.current_block()?;
        context.builder.build_unconditional_branch(merge_bb)?;
        Ok((rhs_val, end_bb))
    };

    // Each recipe fills the true block before the false one, which keeps the order of the merge
    // block's predecessors in the IR stable.
    let bool_type = context.context.bool_type();
    let phi = if is_cand {
        let (rhs_val, rhs_bb) = emit_rhs_and_jump(true_bb)?;
        jump_to_merge(false_bb)?;
        context.builder.position_at_end(merge_bb);
        let phi = context.builder.build_phi(bool_type, "and_res")?;
        phi.add_incoming(&[(&rhs_val, rhs_bb), (&bool_type.const_zero(), false_bb)]);
        phi
    } else {
        jump_to_merge(true_bb)?;
        let (rhs_val, rhs_bb) = emit_rhs_and_jump(false_bb)?;
        context.builder.position_at_end(merge_bb);
        let phi = context.builder.build_phi(bool_type, "or_res")?;
        phi.add_incoming(&[(&bool_type.const_all_ones(), true_bb), (&rhs_val, rhs_bb)]);
        phi
    };
    Ok(phi.as_any_value_enum())
}
