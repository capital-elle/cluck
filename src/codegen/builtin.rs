//! Code generation for calls to built-in operations: inline LLVM code, or a call into libcluck.

use inkwell::module::Linkage;
use inkwell::types::{BasicMetadataTypeEnum, BasicType};
use inkwell::values::{AnyValue, AnyValueEnum, FunctionValue};

use super::error::CodeGenError;
use super::int_ops::emit_int_op;
use super::typespec::{return_type, LLVMTypes};
use super::{to_call_arg, CodeGen, CodeGenContext};
use crate::semantic::builtins::{Implementation, InlineOp, OpType, ResolvedOp, RuntimeFn};
use crate::semantic::sem_tree::{TypeSpec, TypedExpression};

/// Generate a call to a built-in operation, evaluating the arguments in order.
pub fn codegen_builtin_call<'ctx>(
    op: &ResolvedOp,
    args: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let vals = args
        .iter()
        .map(|arg| arg.codegen(context))
        .collect::<Result<Vec<_>, _>>()?;
    emit_builtin(op, &vals, context)
}

/// Generate a chain of calls to a two-argument built-in operation. This loops rather than
/// recursing so that the stack use doesn't grow with the length of the chain.
pub fn codegen_builtin_chain<'ctx>(
    op: &ResolvedOp,
    first: &TypedExpression,
    rest: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let mut result = first.codegen(context)?;
    for arg in rest {
        let arg = arg.codegen(context)?;
        result = emit_builtin(op, &[result, arg], context)?;
    }
    Ok(result)
}

/// Apply a built-in operation to arguments that are already evaluated.
pub fn emit_builtin<'ctx>(
    op: &ResolvedOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if args.len() != op.args().len() {
        return Err(CodeGenError::BuildFailed(format!(
            "{:?} takes {} arguments, but was given {}",
            op.op(),
            op.args().len(),
            args.len()
        )));
    }
    match op.op().implementation {
        Implementation::Inline(InlineOp::Int(int_op)) => emit_int_op(int_op, args, context),
        Implementation::Runtime(runtime) => emit_runtime_call(op, runtime, args, context),
    }
}

fn emit_runtime_call<'ctx>(
    op: &ResolvedOp,
    runtime: RuntimeFn,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let function = runtime_function(op, runtime, context)?;
    let mut call_args = op
        .op()
        .args
        .iter()
        .zip(op.args())
        .zip(args)
        .map(|((op_type, typ), &val)| match op_type {
            OpType::Elem => to_call_arg(encode_word(val, typ, context)?),
            OpType::Int
            | OpType::Bool
            | OpType::Real
            | OpType::String
            | OpType::CharArray
            | OpType::Owner => to_call_arg(val),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if runtime.elem_size {
        let size = element_size(element_type(op)?);
        call_args.push(context.context.i64_type().const_int(size, false).into());
    }
    Ok(context
        .builder
        .build_call(function, &call_args, "call")?
        .as_any_value_enum())
}

/// Find the runtime function's declaration in the module, declaring it on first use.
fn runtime_function<'ctx>(
    op: &ResolvedOp,
    runtime: RuntimeFn,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    if op.op().returns.contains(&OpType::Elem) {
        return Err(CodeGenError::Unimplemented);
    }
    let word_type = context.context.i64_type();
    let mut params: Vec<BasicMetadataTypeEnum> = op
        .op()
        .args
        .iter()
        .zip(op.args())
        .map(|(op_type, typ)| match op_type {
            OpType::Elem => word_type.into(),
            OpType::Int
            | OpType::Bool
            | OpType::Real
            | OpType::String
            | OpType::CharArray
            | OpType::Owner => typ.to_basic_type(context).into(),
        })
        .collect();
    if runtime.elem_size {
        params.push(word_type.into());
    }
    // A CLU proc with no results returns an unused i64, but libcluck's functions are C, so one
    // with no results must be declared void to match its definition.
    let fn_type = match op.returns() {
        [] => context.context.void_type().fn_type(&params, false),
        returns => return_type(returns, context).fn_type(&params, false),
    };
    match context.module.get_function(runtime.symbol) {
        Some(function) if function.get_type() == fn_type => Ok(function),
        Some(_) => Err(CodeGenError::BuildFailed(format!(
            "{} is already declared with a different type",
            runtime.symbol
        ))),
        None => Ok(context
            .module
            .add_function(runtime.symbol, fn_type, Some(Linkage::External))),
    }
}

fn element_type(op: &ResolvedOp) -> Result<&TypeSpec, CodeGenError> {
    match op.owner() {
        TypeSpec::Array(elem) => Ok(elem),
        owner => Err(CodeGenError::BuildFailed(format!(
            "{:?} needs an element size, but {owner} has no element type",
            op.op()
        ))),
    }
}

/// The number of low-order bytes of a word that hold a value of the given type.
fn element_size(elem_type: &TypeSpec) -> u64 {
    match elem_type {
        TypeSpec::Null | TypeSpec::Bool | TypeSpec::Char => 1,
        TypeSpec::Int
        | TypeSpec::Real
        | TypeSpec::String
        | TypeSpec::Array(_)
        | TypeSpec::Stream => 8,
    }
}

/// Encode a value as the 64-bit word that runtime functions take for an element.
fn encode_word<'ctx>(
    val: AnyValueEnum<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let word_type = context.context.i64_type();
    let word = match typ {
        // The zero-extension is a no-op for i64 values, including a call to a proc with no
        // returns, which is typed Null but lowers to i64.
        TypeSpec::Int | TypeSpec::Bool | TypeSpec::Null | TypeSpec::Char => context
            .builder
            .build_int_z_extend_or_bit_cast(val.into_int_value(), word_type, "word")?
            .as_any_value_enum(),
        TypeSpec::Real => context
            .builder
            .build_bit_cast(val.into_float_value(), word_type, "word")?
            .as_any_value_enum(),
        TypeSpec::String | TypeSpec::Array(_) | TypeSpec::Stream => context
            .builder
            .build_ptr_to_int(val.into_pointer_value(), word_type, "word")?
            .as_any_value_enum(),
    };
    Ok(word)
}

#[cfg(test)]
mod tests {
    use inkwell::context::Context;

    use super::*;
    use crate::codegen::array_constructor_tests::{
        run_build, run_module,
        Call::{Addh, Create},
    };
    use crate::semantic::builtins::{ARRAY_CREATE, CONSTRUCTOR_ADDH};
    use crate::semantic::sem_tree::{
        Expression, Module, Primary, Procedure, RoutineBody, Statement, TopLevelItem,
    };
    use crate::testing::utils::snapshot_codegen_context;

    fn array(elem: TypeSpec) -> TypeSpec {
        TypeSpec::Array(Box::new(elem))
    }

    fn typed(typ: TypeSpec, primary: Primary) -> TypedExpression {
        TypedExpression {
            typ,
            exp: Expression::Primary(primary),
        }
    }

    fn call(
        op: &'static crate::semantic::builtins::Operation,
        owner: &TypeSpec,
        args: Vec<TypedExpression>,
    ) -> TypedExpression {
        let op = ResolvedOp::new(op, owner.clone()).unwrap();
        typed(op.returns()[0].clone(), Primary::BuiltinCall { op, args })
    }

    /// A module with one proc, `build`, that returns `exp`.
    fn returning(exp: TypedExpression) -> Module {
        Module {
            components: vec![TopLevelItem::Procedure(Procedure {
                name: "build".to_owned(),
                arg_list: vec![],
                returns: vec![exp.typ.clone()],
                body: RoutineBody {
                    statements: vec![Statement::Return(vec![exp])],
                },
            })],
            external_prototypes: vec![],
        }
    }

    #[test]
    fn runtime_calls_encode_elements_and_pass_the_element_size() {
        let owner = array(TypeSpec::Real);
        let create = call(
            &ARRAY_CREATE,
            &owner,
            vec![typed(TypeSpec::Int, Primary::IntLiteral(3))],
        );
        let addh = call(
            &CONSTRUCTOR_ADDH,
            &owner,
            vec![create, typed(TypeSpec::Real, Primary::RealLiteral(1.5))],
        );
        let llvm_ctx = Context::create();
        let context = snapshot_codegen_context(&llvm_ctx, "clu_module");
        returning(addh).codegen(&context).unwrap();
        context.module.verify().unwrap();

        // 1.5 is passed as its IEEE 754 bits, not converted to an integer.
        insta::assert_snapshot!(context.get_ir(), @r###"
        ; ModuleID = 'clu_module'
        source_filename = "clu_module"
        target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
        target triple = "x86_64-unknown-linux-gnu"

        define ptr @CLU_proc_build() {
        entry:
          %call = call ptr @CLU_RT_array_create(i64 3, i64 8)
          %call1 = call ptr @CLU_RT_array_addh(ptr %call, i64 4609434218613702656)
          ret ptr %call1
        }

        declare ptr @CLU_RT_array_create(i64, i64)

        declare ptr @CLU_RT_array_addh(ptr, i64)
        "###);
    }

    #[test]
    fn arguments_are_evaluated_left_to_right_and_keep_their_positions() {
        let owner = array(array(TypeSpec::Int));
        let low = |value| vec![typed(TypeSpec::Int, Primary::IntLiteral(value))];
        let addh = call(
            &CONSTRUCTOR_ADDH,
            &owner,
            vec![
                call(&ARRAY_CREATE, &owner, low(10)),
                call(&ARRAY_CREATE, &array(TypeSpec::Int), low(20)),
            ],
        );

        // The mock numbers arrays in creation order, so the outer array is 1 and the inner is 2.
        run_module(returning(addh), |returned, calls| {
            assert_eq!(returned, 1);
            assert_eq!(
                calls,
                [
                    Create {
                        low: 10,
                        elem_size: 8
                    },
                    Create {
                        low: 20,
                        elem_size: 8
                    },
                    Addh {
                        array: 1,
                        element: 2
                    },
                ]
            );
        });
    }

    #[test]
    fn type_operation_statements_run_each_time_and_discard_their_results() {
        run_build(
            "size_of = proc(a: array[bool]) returns (int)
                 return (0)
             end size_of
             build = proc() returns (array[bool])
                 i: int := 1
                 while true do
                     array[int]$create(i)
                     if i = 3 then
                         break
                     end
                     i := i + 1
                     if false then
                         array[int]$create(99)
                     end
                 end
                 array[char]$create(size_of(array[bool]$create(5)))
                 return (array[bool]$create(10))
             end build",
            |returned, calls| {
                assert_eq!(returned, 6);
                assert_eq!(
                    calls,
                    [
                        Create {
                            low: 1,
                            elem_size: 8
                        },
                        Create {
                            low: 2,
                            elem_size: 8
                        },
                        Create {
                            low: 3,
                            elem_size: 8
                        },
                        // The argument's own call runs once, before the call it's passed to.
                        Create {
                            low: 5,
                            elem_size: 1
                        },
                        Create {
                            low: 0,
                            elem_size: 1
                        },
                        Create {
                            low: 10,
                            elem_size: 1
                        },
                    ]
                );
            },
        );
    }

    #[test]
    fn element_size_is_the_number_of_bytes_that_hold_the_value() {
        let sizes = [
            (TypeSpec::Null, 1),
            (TypeSpec::Bool, 1),
            (TypeSpec::Char, 1),
            (TypeSpec::Int, 8),
            (TypeSpec::Real, 8),
            (TypeSpec::String, 8),
            (array(TypeSpec::Int), 8),
        ];
        for (typ, size) in sizes {
            assert_eq!(element_size(&typ), size, "element size of {typ}");
        }
    }

    #[test]
    fn a_runtime_symbol_declared_with_another_type_is_an_error() {
        let llvm_ctx = Context::create();
        let context = snapshot_codegen_context(&llvm_ctx, "clu_module");
        let wrong = llvm_ctx.i64_type().fn_type(&[], false);
        context
            .module
            .add_function("CLU_RT_array_create", wrong, Some(Linkage::External));
        let create = call(
            &ARRAY_CREATE,
            &array(TypeSpec::Int),
            vec![typed(TypeSpec::Int, Primary::IntLiteral(1))],
        );

        assert_eq!(
            returning(create).codegen(&context).unwrap_err(),
            CodeGenError::BuildFailed(
                "CLU_RT_array_create is already declared with a different type".to_owned()
            )
        );
    }

    #[test]
    fn the_wrong_number_of_arguments_is_an_error() {
        let llvm_ctx = Context::create();
        let context = snapshot_codegen_context(&llvm_ctx, "clu_module");
        let create = call(&ARRAY_CREATE, &array(TypeSpec::Int), vec![]);

        assert_eq!(
            returning(create).codegen(&context).unwrap_err(),
            CodeGenError::BuildFailed("array$create takes 1 arguments, but was given 0".to_owned())
        );
    }
}
