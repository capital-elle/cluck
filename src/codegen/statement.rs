//! Code generation for statements, conditional bodies, and shared statement lists.

use super::builtin::codegen_builtin_call;
use super::error::CodeGenError;
use super::inkwell_utils::EnumToBasic;
use super::outcome::{caller_buffer, return_status, store_slot, NORMAL};
use super::typespec::LLVMTypes;
use super::{codegen_call, CodeGen, CodeGenContext, LoopTargets};
use crate::semantic::sem_tree;

use inkwell::values::{AnyValue, AnyValueEnum, BasicValueEnum, PointerValue};

fn lookup_vars<'ctx>(
    names: &[String],
    context: &CodeGenContext<'ctx>,
) -> Result<Vec<PointerValue<'ctx>>, CodeGenError> {
    names
        .iter()
        .map(|name| {
            context
                .get_symbol(name)
                .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.clone()))
        })
        .collect()
}

fn store_vars<'ctx>(
    vars: &[PointerValue<'ctx>],
    values: Vec<BasicValueEnum<'ctx>>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    for (&var, value) in vars.iter().zip(values) {
        context.builder.build_store(var, value)?;
    }
    Ok(())
}

/// Emits each statement in order into the current basic block.
///
/// Emission stops at the first terminating statement because an LLVM basic block may contain
/// exactly one terminator. Emitting an instruction after a `ret` would cause the function to fail
/// verification, so statements after a `return` are treated as unreachable and intentionally
/// dropped.
pub(super) fn codegen_statements<'ctx>(
    statements: &[sem_tree::Statement],
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    for statement in statements {
        statement.codegen(context)?;
        if statement.terminates() {
            break;
        }
    }
    Ok(())
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Statement {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        match self {
            sem_tree::Statement::Return(exprs) => {
                let mut values = Vec::with_capacity(exprs.len());
                for exp in exprs {
                    let value = exp.codegen(context)?;
                    values.push(
                        BasicValueEnum::try_from(value)
                            .map_err(|()| CodeGenError::UnsupportedType)?,
                    );
                }
                // Every result is evaluated before any slot is written.
                let out = caller_buffer(context)?;
                for (index, (value, exp)) in (0u32..).zip(values.into_iter().zip(exprs)) {
                    store_slot(out, index, value, &exp.typ, context)?;
                }
                return_status(NORMAL, context)?;
                Ok(context.context.i32_type().const_zero().as_any_value_enum())
            }
            sem_tree::Statement::InitializeVariable { name, typ, exp } => {
                // start by allocating the variable
                let var = context.build_entry_alloca(typ.to_basic_type(context), name)?;
                context.add_symbol(name, var, typ)?;
                // Emit the initialization code.
                let init_val = exp.codegen(context)?;
                // store the value in the variable
                context
                    .builder
                    .build_store(var, init_val.to_basic_value()?)?;

                Ok(context.context.i32_type().const_zero().as_any_value_enum()) // We're not returning anything here
            }
            sem_tree::Statement::Decl { vars, typ } => {
                for name in vars {
                    let var = context.build_entry_alloca(typ.to_basic_type(context), name)?;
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
                context.builder.build_store(var, exp_val)?;
                Ok(context.context.i32_type().const_zero().as_any_value_enum()) // We're not returning anything here
            }
            sem_tree::Statement::While { condition, body } => {
                let my_function = context.current_function()?;
                let cond_bb = context.context.append_basic_block(my_function, "whilecond");
                let body_bb = context.context.append_basic_block(my_function, "whilebody");
                let exit_bb = context.context.append_basic_block(my_function, "whileexit");

                context.builder.build_unconditional_branch(cond_bb)?;

                // The condition is re-evaluated before every iteration.
                context.builder.position_at_end(cond_bb);
                let cond_val = condition.codegen(context)?;
                let cond_val = cond_val.to_basic_value()?;
                let cond_val = context.builder.build_int_compare(
                    inkwell::IntPredicate::NE,
                    cond_val.into_int_value(),
                    context.context.bool_type().const_zero(),
                    "whilecond",
                )?;
                context
                    .builder
                    .build_conditional_branch(cond_val, body_bb, exit_bb)?;

                context.builder.position_at_end(body_bb);
                let targets = LoopTargets {
                    continue_block: cond_bb,
                    break_block: exit_bb,
                };
                context.with_loop(targets, || context.with_scope(|| body.codegen(context)))?;
                if !body.terminates() {
                    context.builder.build_unconditional_branch(cond_bb)?;
                }

                // Blocks emitted for the body (e.g. nested loops) were appended after `exit_bb`.
                // Move it back to the end so that execution after the loop continues in the
                // function's last block, which is where the implicit return is added.
                let last_bb = my_function.get_last_basic_block().unwrap();
                if last_bb != exit_bb {
                    exit_bb.move_after(last_bb).map_err(|()| {
                        CodeGenError::BuildFailed("failed to reorder while exit block".to_owned())
                    })?;
                }
                context.builder.position_at_end(exit_bb);
                Ok(context.context.i32_type().const_zero().as_any_value_enum())
            }
            sem_tree::Statement::Break | sem_tree::Statement::Continue => {
                // Semantic analysis rejects `break` and `continue` outside a loop.
                let targets = context.innermost_loop().ok_or_else(|| {
                    CodeGenError::BuildFailed("break or continue outside of a loop".to_owned())
                })?;
                let target = if matches!(self, sem_tree::Statement::Break) {
                    targets.break_block
                } else {
                    targets.continue_block
                };
                context.builder.build_unconditional_branch(target)?;
                Ok(context.context.i32_type().const_zero().as_any_value_enum())
            }
            sem_tree::Statement::If {
                condition,
                then,
                else_,
            } => {
                let cond_val = condition.codegen(context)?;
                let cond_val = cond_val.to_basic_value()?;
                let cond_val = context.builder.build_int_compare(
                    inkwell::IntPredicate::NE,
                    cond_val.into_int_value(),
                    context.context.bool_type().const_zero(),
                    "ifcond",
                )?;

                let my_function = context.current_function()?;
                let then_bb = context.context.append_basic_block(my_function, "then");
                let else_bb = context.context.append_basic_block(my_function, "else");
                let merge_bb = context.context.append_basic_block(my_function, "ifcont");

                context
                    .builder
                    .build_conditional_branch(cond_val, then_bb, else_bb)?;

                context.builder.position_at_end(then_bb);
                context.with_scope(|| then.codegen(context))?;
                if !then.terminates() {
                    context.builder.build_unconditional_branch(merge_bb)?;
                }
                context.builder.position_at_end(else_bb);
                if let Some(e) = else_ {
                    context.with_scope(|| e.codegen(context))?;
                }
                if else_.is_none() || !else_.as_ref().unwrap().terminates() {
                    context.builder.build_unconditional_branch(merge_bb)?;
                }
                context.builder.position_at_end(merge_bb);
                if self.terminates() {
                    context.builder.build_unreachable()?;
                }
                Ok(context.context.i32_type().const_zero().as_any_value_enum())
            }
            sem_tree::Statement::Block(body) => {
                // A block has no control flow of its own, so its body is emitted inline into the
                // current basic block. It only needs a scope for the names it declares.
                context.with_scope(|| body.codegen(context))
            }
            sem_tree::Statement::Invocation { target, args } => {
                codegen_call(target, args, None, context)?;
                Ok(context.context.i32_type().const_zero().as_any_value_enum())
            }
            sem_tree::Statement::BuiltinCall { op, args } => {
                codegen_builtin_call(op, args, context)
            }
            sem_tree::Statement::MultiAssign { names, exps } => {
                if names.len() != exps.len() {
                    return Err(CodeGenError::BuildFailed(format!(
                        "multiple assignment has {} targets and {} expressions",
                        names.len(),
                        exps.len()
                    )));
                }
                let vars = lookup_vars(names, context)?;
                // Evaluate every right-hand expression before any store so reads see the old values.
                let mut values = Vec::with_capacity(exps.len());
                for exp in exps {
                    let value = exp.codegen(context)?;
                    values.push(
                        BasicValueEnum::try_from(value)
                            .map_err(|()| CodeGenError::UnsupportedType)?,
                    );
                }
                store_vars(&vars, values, context)?;
                Ok(context.context.i32_type().const_zero().as_any_value_enum())
            }
            sem_tree::Statement::MultiAssignInvocation {
                names,
                target,
                args,
            } => {
                let vars = lookup_vars(names, context)?;
                let values = codegen_call(target, args, Some(vars.len()), context)?;
                store_vars(&vars, values, context)?;
                Ok(context.context.i32_type().const_zero().as_any_value_enum())
            }
            sem_tree::Statement::MultiAssignBuiltinCall { .. } => Err(CodeGenError::Unimplemented),
            sem_tree::Statement::DeclInit { vars, assign } => {
                for (name, typ) in vars {
                    let var = context.build_entry_alloca(typ.to_basic_type(context), name)?;
                    context.add_symbol(name, var, typ)?;
                }
                assign.codegen(context)
            }
        }
    }
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Body {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        codegen_statements(&self.statements, context)?;
        Ok(context.context.i32_type().const_zero().as_any_value_enum())
    }
}

#[cfg(test)]
mod tests {
    use super::super::error::CodeGenError;
    use super::super::CodeGen;
    use crate::semantic::sem_tree::{
        Body, Expression, Primary, Statement, TypeSpec, TypedExpression,
    };
    use crate::testing::utils::snapshot_codegen_context;

    fn block(statements: Vec<Statement>) -> Statement {
        Statement::Block(Body { statements })
    }

    fn declare(name: &str) -> Statement {
        Statement::Decl {
            vars: vec![name.to_owned()],
            typ: TypeSpec::Int,
        }
    }

    #[test]
    fn failed_block_restores_scopes_for_later_statements() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "test");
        let function = context
            .module
            .add_function("f", llvm.i64_type().fn_type(&[], false), None);
        context
            .builder
            .position_at_end(llvm.append_basic_block(function, "entry"));
        declare("existing").codegen(&context).unwrap();

        // `missing` is never declared, so codegen fails inside the nested block after `local`
        // has been added to the block's scope.
        let failing = block(vec![
            declare("local"),
            block(vec![Statement::Assign {
                name: "missing".to_owned(),
                exp: TypedExpression {
                    typ: TypeSpec::Int,
                    exp: Expression::Primary(Primary::IntLiteral(1)),
                },
            }]),
        ]);
        assert_eq!(
            failing.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing".to_owned())
        );
        assert_eq!(context.scopes.borrow().len(), 1);
        assert!(context.get_symbol("local").is_none());
        assert!(context.get_symbol("existing").is_some());

        // The failed block's names are gone, so the same context can declare them again.
        block(vec![declare("local")]).codegen(&context).unwrap();
        declare("local").codegen(&context).unwrap();
        assert_eq!(context.scopes.borrow().len(), 1);
    }

    #[test]
    fn failed_while_body_leaves_the_loop_and_its_scope() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "test");
        let function = context
            .module
            .add_function("f", llvm.i64_type().fn_type(&[], false), None);
        context
            .builder
            .position_at_end(llvm.append_basic_block(function, "entry"));

        let failing = Statement::While {
            condition: TypedExpression {
                typ: TypeSpec::Bool,
                exp: Expression::Primary(Primary::BoolLiteral(true)),
            },
            body: Body {
                statements: vec![
                    declare("loop_local"),
                    Statement::Assign {
                        name: "missing".to_owned(),
                        exp: TypedExpression {
                            typ: TypeSpec::Int,
                            exp: Expression::Primary(Primary::IntLiteral(1)),
                        },
                    },
                ],
            },
        };
        assert_eq!(
            failing.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing".to_owned())
        );
        assert_eq!(context.scopes.borrow().len(), 1);
        assert!(context.innermost_loop().is_none());
        assert!(context.get_symbol("loop_local").is_none());
    }

    #[test]
    fn failed_if_branches_restore_scopes_for_later_statements() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "test");
        let function = context
            .module
            .add_function("f", llvm.i64_type().fn_type(&[], false), None);
        context
            .builder
            .position_at_end(llvm.append_basic_block(function, "entry"));
        declare("existing").codegen(&context).unwrap();

        let assign_missing = |name: &str| Statement::Assign {
            name: name.to_owned(),
            exp: TypedExpression {
                typ: TypeSpec::Int,
                exp: Expression::Primary(Primary::IntLiteral(1)),
            },
        };
        let cond = || TypedExpression {
            typ: TypeSpec::Bool,
            exp: Expression::Primary(Primary::BoolLiteral(true)),
        };

        let failing_then = Statement::If {
            condition: cond(),
            then: Body {
                statements: vec![declare("then_local"), assign_missing("missing_then")],
            },
            else_: None,
        };
        assert_eq!(
            failing_then.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing_then".to_owned())
        );
        assert_eq!(context.scopes.borrow().len(), 1);
        assert!(context.get_symbol("then_local").is_none());
        assert!(context.get_symbol("existing").is_some());

        let failing_else = Statement::If {
            condition: cond(),
            then: Body {
                statements: vec![declare("then_local")],
            },
            else_: Some(Body {
                statements: vec![declare("else_local"), assign_missing("missing_else")],
            }),
        };
        assert_eq!(
            failing_else.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing_else".to_owned())
        );
        assert_eq!(context.scopes.borrow().len(), 1);
        assert!(context.get_symbol("then_local").is_none());
        assert!(context.get_symbol("else_local").is_none());
        assert!(context.get_symbol("existing").is_some());

        declare("then_local").codegen(&context).unwrap();
        declare("else_local").codegen(&context).unwrap();
        assert_eq!(context.scopes.borrow().len(), 1);
    }
}
