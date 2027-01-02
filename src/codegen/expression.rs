//! Code generation for expressions: literals, variables, calls and short-circuit `cand`/`cor`.

use super::any::{finish_conversion, unconverted};
use super::builtin::{codegen_builtin_call, codegen_builtin_chain, decode_word};
use super::error::CodeGenError;
use super::instance::builtin_record;
use super::record::codegen_field_constructor;
use super::routine_value::named_record;
use super::statement::evaluate;
use super::{CodeGen, CodeGenContext, codegen_call};
use crate::parser::ast;
use crate::semantic::sem_tree;

use inkwell::AddressSpace;
use inkwell::basic_block::BasicBlock;
use inkwell::module::Linkage;
use inkwell::values::{AnyValue, AnyValueEnum, IntValue};

pub(super) const UNDESUGARED_OPERATOR_ERROR: &str =
    "operator reached codegen without being desugared";

impl<'ctx> CodeGen<'ctx> for sem_tree::TypedExpression {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        match &self.exp {
            sem_tree::Expression::Primary(p) => p.codegen(context),
            sem_tree::Expression::BinaryExp {
                op: op @ (ast::BinaryOp::Cand | ast::BinaryOp::Cor),
                left,
                right,
            } => codegen_short_circuit(context, left, right, op),
            sem_tree::Expression::Up(_) | sem_tree::Expression::ToAny(_) => {
                let value = evaluate(unconverted(self), context)?;
                Ok(finish_conversion(self, value, context)?.as_any_value_enum())
            }
            sem_tree::Expression::Down(value) => {
                if !matches!(value.typ, sem_tree::TypeSpec::Cluster(_)) {
                    return Err(CodeGenError::BuildFailed(format!(
                        "down from {}, which is not a cluster type",
                        value.typ
                    )));
                }
                let word = value.codegen(context)?.into_int_value();
                let value = decode_word(word, &self.typ, context)?;
                Ok(value.as_any_value_enum())
            }
            sem_tree::Expression::UnaryExp { .. } | sem_tree::Expression::BinaryExp { .. } => Err(
                CodeGenError::BuildFailed(UNDESUGARED_OPERATOR_ERROR.to_owned()),
            ),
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
            sem_tree::Primary::RoutineRef(name) => {
                let record = named_record(name, context)?;
                Ok(record.as_pointer_value().as_any_value_enum())
            }
            sem_tree::Primary::BuiltinRef(op) => {
                Ok(builtin_record(op, context)?.as_any_value_enum())
            }
            sem_tree::Primary::Force(target) => {
                Ok(super::instance::force_record(target, context)?.as_any_value_enum())
            }
            sem_tree::Primary::Required(index) => {
                Ok(super::instance::required(*index, context)?.as_any_value_enum())
            }
            sem_tree::Primary::Instance(instance) => {
                Ok(super::instance::record(instance, context)?.as_any_value_enum())
            }
            sem_tree::Primary::Parameter(id) => Ok(decode_word(
                super::instance::word(id, context)?,
                &context.symbol_type(&id.name)?,
                context,
            )?
            .as_any_value_enum()),
            sem_tree::Primary::Indirect(_) => Err(CodeGenError::UnsupportedType),
            sem_tree::Primary::Identifier(name) => Ok(context
                .variable(name)?
                .load(name, context)?
                .as_any_value_enum()),
            sem_tree::Primary::CheckedIdentifier(name) => Ok(context
                .variable(name)?
                .load_checked(name, context)?
                .as_any_value_enum()),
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
            sem_tree::Primary::SequenceConstructor { .. } => Err(CodeGenError::BuildFailed(
                "sequence constructor reached codegen without being desugared".to_owned(),
            )),
            sem_tree::Primary::FieldConstructor { typ, fields } => {
                codegen_field_constructor(typ, fields, context)
            }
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

/// `cand` and `cor`, which evaluate `rhs` only when `lhs` doesn't decide the result already:
/// `false cand x` is false, and `true cor x` is true.
fn codegen_short_circuit<'ctx>(
    context: &CodeGenContext<'ctx>,
    lhs: &sem_tree::TypedExpression,
    rhs: &sem_tree::TypedExpression,
    op: &ast::BinaryOp,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if lhs.typ != sem_tree::TypeSpec::Bool || rhs.typ != sem_tree::TypeSpec::Bool {
        return Err(CodeGenError::UnsupportedType);
    }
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

#[cfg(test)]
mod tests {
    use inkwell::context::Context;

    use super::*;
    use crate::parser::ast::{BinaryOp, UnaryOp};
    use crate::semantic::sem_tree::{
        Expression, Module, Primary, Procedure, RoutineBody, Statement, TopLevelItem, TypeSpec,
        TypedExpression,
    };
    use crate::testing::utils::snapshot_codegen_context;

    fn typed(typ: TypeSpec, exp: Expression) -> TypedExpression {
        TypedExpression { typ, exp }
    }

    fn int_lit(n: i64) -> TypedExpression {
        typed(TypeSpec::Int, Expression::Primary(Primary::IntLiteral(n)))
    }

    fn bool_lit(b: bool) -> TypedExpression {
        typed(TypeSpec::Bool, Expression::Primary(Primary::BoolLiteral(b)))
    }

    fn returning(exp: TypedExpression) -> Module {
        Module {
            components: vec![TopLevelItem::Procedure(Procedure {
                parameters: Default::default(),
                name: "build".to_owned(),
                arg_list: vec![],
                returns: vec![exp.typ.clone()],
                signals: vec![],
                body: RoutineBody {
                    own_vars: vec![],
                    statements: vec![Statement::Return(vec![exp])],
                },
            })],
            external_prototypes: vec![],
        }
    }

    #[test]
    fn invalid_indirect_calls_leave_the_builder_usable() {
        use crate::semantic::sem_tree::RoutineType;
        let llvm = Context::create();
        let ctx = snapshot_codegen_context(&llvm, "test");
        let function = ctx
            .module
            .add_function("f", llvm.void_type().fn_type(&[], false), None);
        let entry = llvm.append_basic_block(function, "entry");
        ctx.builder.position_at_end(entry);
        let ptr = llvm.ptr_type(AddressSpace::default());
        let var = ctx.builder.build_alloca(ptr, "callback").unwrap();
        let signature = |result| {
            TypeSpec::Procedure(
                RoutineType {
                    args: vec![TypeSpec::Int],
                    results: vec![result],
                    signals: vec![],
                }
                .into(),
            )
        };
        ctx.add_symbol("callback", var, &signature(TypeSpec::Int))
            .unwrap();
        let target = |result| {
            Primary::Indirect(Box::new(typed(
                signature(result),
                Expression::Primary(Primary::Identifier("callback".into())),
            )))
        };
        let before = ctx.get_ir();
        for (result, args, count) in [
            (TypeSpec::Int, vec![int_lit(1)], 2),
            (TypeSpec::Int, vec![], 1),
            (TypeSpec::Int, vec![bool_lit(true)], 1),
            (TypeSpec::Bool, vec![int_lit(1)], 1),
        ] {
            assert!(codegen_call(&target(result), &args, Some(count), &ctx).is_err());
            assert_eq!(ctx.get_ir(), before);
        }
        // This function has no output buffer to receive a failure.
        assert!(ctx.load_for_symbol("callback").is_err());
        assert_eq!(ctx.get_ir(), before);
        assert_eq!(ctx.current_block().unwrap(), entry);
        ctx.builder.build_return(None).unwrap();
        ctx.module.verify().unwrap();
    }

    #[test]
    fn direct_expression_codegen_can_resume_after_emitting_a_routine() {
        let llvm = Context::create();
        let ctx = snapshot_codegen_context(&llvm, "test");
        let ty = crate::codegen::outcome::routine_type(&[], &ctx);
        let function = ctx.module.add_function("f", ty, None);
        ctx.builder
            .position_at_end(llvm.append_basic_block(function, "entry"));
        let add = Primary::BuiltinCall {
            op: crate::semantic::builtins::lookup(&TypeSpec::Int, "add").unwrap(),
            args: vec![int_lit(i64::MAX), int_lit(1)],
        };
        let sum = add.codegen(&ctx).unwrap().into_int_value();
        let end = ctx
            .builder
            .build_return(Some(&llvm.i32_type().const_zero()))
            .unwrap();
        ctx.builder.position_before(&end);
        returning(int_lit(3)).codegen(&ctx).unwrap();
        let out = function.get_first_param().unwrap().into_pointer_value();
        ctx.builder.build_store(out, sum).unwrap();
        ctx.module.verify().unwrap();
    }

    #[test]
    fn boolean_not_rejects_non_boolean_operands() {
        let llvm = Context::create();
        let ctx = snapshot_codegen_context(&llvm, "test");
        let function = ctx
            .module
            .add_function("f", llvm.void_type().fn_type(&[], false), None);
        ctx.builder
            .position_at_end(llvm.append_basic_block(function, "entry"));

        let bad_copy = Primary::BuiltinCall {
            op: crate::semantic::builtins::lookup(&TypeSpec::Bool, "copy").unwrap(),
            args: vec![int_lit(5)],
        };
        for operand in [
            int_lit(5),
            typed(TypeSpec::Bool, Expression::Primary(bad_copy)),
            typed(TypeSpec::Null, Expression::Primary(Primary::Nil)),
            typed(TypeSpec::Bool, Expression::Primary(Primary::Nil)),
            typed(TypeSpec::Bool, int_lit(5).exp),
            typed(TypeSpec::Int, bool_lit(true).exp),
        ] {
            let call = Primary::BuiltinCall {
                op: crate::semantic::builtins::lookup(&TypeSpec::Bool, "not").unwrap(),
                args: vec![operand],
            };
            assert_eq!(
                call.codegen(&ctx).unwrap_err(),
                CodeGenError::UnsupportedType
            );
        }
    }

    #[test]
    fn undesugared_operators_are_rejected_by_codegen() {
        let unary = typed(
            TypeSpec::Bool,
            Expression::UnaryExp {
                op: UnaryOp::Not,
                exp: Box::new(int_lit(5)),
            },
        );
        let binary = typed(
            TypeSpec::Int,
            Expression::BinaryExp {
                op: BinaryOp::Add,
                left: Box::new(int_lit(1)),
                right: Box::new(int_lit(2)),
            },
        );
        let expected = CodeGenError::BuildFailed(UNDESUGARED_OPERATOR_ERROR.to_owned());

        for (exp, valid_replacement) in [(unary, bool_lit(true)), (binary, int_lit(3))] {
            let llvm = Context::create();
            let mod_ctx = snapshot_codegen_context(&llvm, "clu_module");
            assert_eq!(
                returning(exp.clone()).codegen(&mod_ctx).unwrap_err(),
                expected
            );
            // Buffer sizing fails before creating the entry block, so the module stays valid if
            // the same procedure is emitted again with a valid body.
            returning(valid_replacement).codegen(&mod_ctx).unwrap();
            mod_ctx.module.verify().unwrap();

            let expr_ctx = snapshot_codegen_context(&llvm, "clu_expr");
            let function =
                expr_ctx
                    .module
                    .add_function("f", llvm.i64_type().fn_type(&[], false), None);
            expr_ctx
                .builder
                .position_at_end(llvm.append_basic_block(function, "entry"));
            assert_eq!(exp.codegen(&expr_ctx).unwrap_err(), expected);
        }
    }

    #[test]
    fn short_circuit_rejects_non_bool_operands_before_emitting_them() {
        let missing_int = typed(
            TypeSpec::Int,
            Expression::Primary(Primary::Identifier("missing".to_owned())),
        );
        let bad_cand = typed(
            TypeSpec::Bool,
            Expression::BinaryExp {
                op: BinaryOp::Cand,
                left: Box::new(bool_lit(true)),
                right: Box::new(missing_int.clone()),
            },
        );
        let bad_cor = typed(
            TypeSpec::Bool,
            Expression::BinaryExp {
                op: BinaryOp::Cor,
                left: Box::new(missing_int),
                right: Box::new(bool_lit(false)),
            },
        );

        for exp in [bad_cand, bad_cor] {
            let llvm = Context::create();
            let ctx = snapshot_codegen_context(&llvm, "clu_module");
            assert_eq!(
                returning(exp).codegen(&ctx).unwrap_err(),
                CodeGenError::UnsupportedType
            );
        }
    }
}
