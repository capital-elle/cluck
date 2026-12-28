//! Code generation for calls to built-in operations: inline LLVM code, or a call into libcluck.

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::types::BasicTypeEnum;
use inkwell::values::{AnyValue, AnyValueEnum, BasicValueEnum, FunctionValue, IntValue};

use super::any::evaluate_all;
use super::bool_ops::emit_bool_op;
use super::char_ops::emit_char_op;
use super::error::CodeGenError;
use super::expression::UNDESUGARED_OPERATOR_ERROR;
use super::int_ops::emit_int_op;
use super::null_ops::emit_null_op;
use super::outcome::{call_routine, load_slot, routine_type};
use super::real_ops::emit_real_op;
use super::record::emit_component_op;
use super::record_ops::{emit_helper_call, emit_identity};
use super::typespec::LLVMTypes;
use super::{CodeGen, CodeGenContext, to_call_arg};
use crate::parser::ast;
use crate::semantic::builtins::{
    BuiltinType, Implementation, InlineOp, OpType, ResolvedOp, RuntimeFn,
};
use crate::semantic::sem_tree::{ExceptionSpec, Expression, Primary, TypeSpec, TypedExpression};

/// Generate a call to a built-in operation, evaluating the arguments in order.
///
/// Peels receiver-first chains of built-in calls (such as deep `r.a.b...` or `.a[1]` chains)
/// iteratively so long chains cannot overflow the stack while preserving left-to-right evaluation.
pub fn codegen_builtin_call<'ctx>(
    op: &ResolvedOp,
    args: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let mut chain = Vec::new();
    let mut cur_op = op;
    let mut cur_args = args;
    while let [first, rest @ ..] = cur_args {
        if let Expression::Primary(Primary::BuiltinCall {
            op: inner_op,
            args: inner_args,
        }) = &first.exp
        {
            chain.push((cur_op, first, rest));
            cur_op = inner_op;
            cur_args = inner_args;
        } else {
            break;
        }
    }
    if let [first, rest @ ..] = cur_args {
        check_component_args(cur_op, first, rest, context)?;
    }
    let evaluate = |args| -> Result<Vec<_>, CodeGenError> {
        let values = evaluate_all(args, context)?.into_iter();
        Ok(values.map(|value| value.as_any_value_enum()).collect())
    };
    let mut result = emit_builtin(cur_op, &evaluate(cur_args)?, context)?;
    while let Some((outer_op, first, rest)) = chain.pop() {
        check_component_args(outer_op, first, rest, context)?;
        let mut outer_vals = vec![result];
        outer_vals.extend(evaluate(rest)?);
        result = emit_builtin(outer_op, &outer_vals, context)?;
    }
    Ok(result)
}

/// Ensure a compound operation's arguments match its semantic signature in both their
/// `TypedExpression` annotations and the actual semantic types produced by their expressions,
/// since distinct object layouts all lower to opaque LLVM pointers.
fn check_component_args(
    op: &ResolvedOp,
    receiver: &TypedExpression,
    rest: &[TypedExpression],
    context: &CodeGenContext<'_>,
) -> Result<(), CodeGenError> {
    if !is_compound_op(op) {
        return Ok(());
    }
    check_arg_count(op, 1 + rest.len())?;
    for (arg, expected) in std::iter::once(receiver).chain(rest).zip(op.args()) {
        if &arg.typ != expected {
            return Err(CodeGenError::BuildFailed(format!(
                "{op} argument has type {}, expected {expected}",
                arg.typ
            )));
        }
        let actual = actual_expression_type(arg, context)?;
        if &actual != expected {
            return Err(CodeGenError::BuildFailed(format!(
                "{op} argument expression produces {actual}, expected {expected}"
            )));
        }
    }
    Ok(())
}

fn is_compound_op(op: &ResolvedOp) -> bool {
    matches!(
        op.op().owner,
        BuiltinType::Record | BuiltinType::Struct | BuiltinType::Oneof | BuiltinType::Variant
    )
}

pub(super) fn actual_expression_type(
    mut typed: &TypedExpression,
    context: &CodeGenContext<'_>,
) -> Result<TypeSpec, CodeGenError> {
    loop {
        match &typed.exp {
            Expression::Primary(primary) => match primary {
                Primary::RoutineRef(name) => {
                    return context
                        .routines
                        .borrow()
                        .get(name)
                        .map(|routine| routine.signature.value_type())
                        .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.clone()));
                }
                Primary::BuiltinRef(op) => return Ok(op.value_type()),
                Primary::Force(target) => return Ok(TypeSpec::force(target.clone())),
                Primary::Required(_) | Primary::Instance(_) => return Ok(typed.typ.clone()),
                Primary::Parameter(id) => return context.symbol_type(&id.name),
                Primary::Indirect(_) => return Err(CodeGenError::UnsupportedType),
                Primary::Nil => return Ok(TypeSpec::Null),
                Primary::BoolLiteral(_) => return Ok(TypeSpec::Bool),
                Primary::IntLiteral(_) => return Ok(TypeSpec::Int),
                Primary::RealLiteral(_) => return Ok(TypeSpec::Real),
                Primary::CharLiteral(_) => return Ok(TypeSpec::Char),
                Primary::StringLiteral(_) => return Ok(TypeSpec::String),
                Primary::Identifier(name) | Primary::CheckedIdentifier(name) => {
                    return context.symbol_type(name);
                }
                Primary::Invocation { target, .. } => {
                    return match context.proc_signature(target)?.results.as_slice() {
                        [result] => Ok(result.clone()),
                        _ => Err(CodeGenError::BuildFailed(
                            "call used as component argument does not return a single value"
                                .to_owned(),
                        )),
                    };
                }
                Primary::ChainedCall { first, rest, .. } if rest.is_empty() => {
                    // `codegen_builtin_chain` returns `first` unchanged when `rest` is empty.
                    typed = first;
                }
                Primary::BuiltinCall { op, .. } | Primary::ChainedCall { op, .. } => {
                    return match op.returns() {
                        [result] => Ok(result.clone()),
                        _ => Err(CodeGenError::BuildFailed(format!(
                            "{op} does not return a single value"
                        ))),
                    };
                }
                Primary::FieldConstructor { typ, .. } => return Ok(typ.clone()),
                Primary::ArrayConstructor { elem_type, .. } => {
                    return Ok(TypeSpec::Array(std::sync::Arc::new(elem_type.clone())));
                }
                Primary::SequenceConstructor { elem_type, .. } => {
                    return Ok(TypeSpec::Sequence(std::sync::Arc::new(elem_type.clone())));
                }
            },
            Expression::BinaryExp {
                op: ast::BinaryOp::Cand | ast::BinaryOp::Cor,
                ..
            } => return Ok(TypeSpec::Bool),
            Expression::UnaryExp { .. } | Expression::BinaryExp { .. } => {
                return Err(CodeGenError::BuildFailed(
                    UNDESUGARED_OPERATOR_ERROR.to_owned(),
                ));
            }
            // A conversion produces its annotated type: `Up` checks that it is a cluster, and
            // `Down` decodes the word as that type.
            Expression::Up(_) | Expression::Down(_) => return Ok(typed.typ.clone()),
            Expression::ToAny(_) => return Ok(TypeSpec::Any),
        }
    }
}

/// Generate a chain of calls to a two-argument built-in operation. This loops rather than
/// recursing so that the stack use doesn't grow with the length of the chain.
pub fn codegen_builtin_chain<'ctx>(
    op: &ResolvedOp,
    first: &TypedExpression,
    rest: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if is_compound_op(op) {
        return Err(CodeGenError::BuildFailed(format!(
            "{op} cannot be used in a chained built-in call"
        )));
    }
    let mut result = first.codegen(context)?;
    for arg in rest {
        let arg = arg.codegen(context)?;
        result = emit_builtin(op, &[result, arg], context)?;
    }
    Ok(result)
}

fn check_arg_count(op: &ResolvedOp, count: usize) -> Result<(), CodeGenError> {
    if count != op.args().len() {
        return Err(CodeGenError::BuildFailed(format!(
            "{op} takes {} arguments, but was given {count}",
            op.args().len()
        )));
    }
    Ok(())
}

/// Apply a built-in operation to arguments that are already evaluated.
pub fn emit_builtin<'ctx>(
    op: &ResolvedOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    check_arg_count(op, args.len())?;
    match op.op().implementation {
        Implementation::Inline(InlineOp::Null(null_op)) => emit_null_op(null_op, args, context),
        Implementation::Inline(InlineOp::Bool(bool_op)) => emit_bool_op(bool_op, args, context),
        Implementation::Inline(InlineOp::Int(int_op)) => emit_int_op(int_op, args, context),
        Implementation::Inline(InlineOp::Real(real_op)) => emit_real_op(real_op, args, context),
        Implementation::Inline(InlineOp::Char(char_op)) => emit_char_op(char_op, args, context),
        Implementation::Inline(InlineOp::Component(component_op)) => {
            emit_component_op(op, component_op, args, context)
        }
        Implementation::Inline(InlineOp::Union(kind)) => {
            super::tagged_union::emit(op, kind, args, context)
        }
        Implementation::Inline(InlineOp::ReturnArgument) => Ok(args[0]),
        Implementation::Inline(InlineOp::Identity) => emit_identity(op, args, context),
        Implementation::Helper(_) => emit_helper_call(op, args, context),
        Implementation::Iterator(_) | Implementation::Collection { .. } => {
            Err(CodeGenError::UnsupportedType)
        }
        Implementation::Runtime(runtime) => emit_runtime_call(op, runtime, args, context),
    }
}

fn emit_runtime_call<'ctx>(
    op: &ResolvedOp,
    runtime: RuntimeFn,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    // Look up the result type before emitting the call, so a failure leaves the block as it was.
    let result = match op.returns() {
        [] => None,
        [result] => Some(result),
        _ => return Err(CodeGenError::Unimplemented),
    };
    let buffer = call_runtime(op, runtime, args, context)?;
    Ok(match result {
        Some(result) => load_slot(buffer, 0, result, "result", context)?.as_any_value_enum(),
        // An operation without results is only ever a statement, which ignores this.
        None => context.context.i32_type().const_zero().as_any_value_enum(),
    })
}

pub(super) fn multi_result_call<'ctx>(
    op: &ResolvedOp,
    args: &[TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<inkwell::values::PointerValue<'ctx>, CodeGenError> {
    let Implementation::Runtime(runtime) = op.op().implementation else {
        return Err(CodeGenError::UnsupportedType);
    };
    check_arg_count(op, args.len())?;
    let values = evaluate_all(args, context)?
        .into_iter()
        .map(|v| v.as_any_value_enum())
        .collect::<Vec<_>>();
    call_runtime(op, runtime, &values, context)
}

fn call_runtime<'ctx>(
    op: &ResolvedOp,
    runtime: RuntimeFn,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<inkwell::values::PointerValue<'ctx>, CodeGenError> {
    let function = runtime_function(op, runtime, context)?;
    let mut call_args = op
        .op()
        .args
        .iter()
        .zip(op.args())
        .zip(args)
        .map(|((op_type, typ), &val)| match op_type {
            OpType::Elem => to_call_arg(encode_word(val, typ, context)?),
            OpType::Component => Err(CodeGenError::Unimplemented),
            OpType::Null
            | OpType::Bool
            | OpType::Int
            | OpType::Real
            | OpType::Char
            | OpType::String
            | OpType::Date
            | OpType::Istream
            | OpType::FileName
            | OpType::CharArray
            | OpType::CharSequence
            | OpType::ElemArray
            | OpType::Owner
            | OpType::OwnerOneof
            | OpType::OwnerVariant
            | OpType::OwnerRecord => to_call_arg(val),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if runtime.elem_size {
        let size = match element_type(op)? {
            TypeSpec::Parameter(id) => super::instance::width(id, context)?,
            typ => context
                .context
                .i64_type()
                .const_int(element_size(typ), false),
        };
        call_args.push(size.into());
    }
    let mut signals: Vec<ExceptionSpec> = op
        .signals()
        .map(|(name, types)| ExceptionSpec {
            name: name.to_owned(),
            types: types.to_vec(),
        })
        .collect();
    signals.sort_by(|a, b| a.name.cmp(&b.name));
    call_routine(function, &call_args, &signals, context)
}

/// Find the runtime function's declaration in the module, declaring it on first use.
pub(super) fn runtime_function<'ctx>(
    op: &ResolvedOp,
    runtime: RuntimeFn,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let word_type = context.context.i64_type();
    let mut params: Vec<BasicTypeEnum> = op
        .op()
        .args
        .iter()
        .zip(op.args())
        .map(|(op_type, typ)| {
            Ok(match op_type {
                OpType::Elem => word_type.into(),
                OpType::Component => return Err(CodeGenError::Unimplemented),
                OpType::Null
                | OpType::Bool
                | OpType::Int
                | OpType::Real
                | OpType::Char
                | OpType::String
                | OpType::Date
                | OpType::Istream
                | OpType::FileName
                | OpType::CharArray
                | OpType::CharSequence
                | OpType::ElemArray
                | OpType::Owner
                | OpType::OwnerOneof
                | OpType::OwnerVariant
                | OpType::OwnerRecord => typ.to_basic_type(context),
            })
        })
        .collect::<Result<Vec<_>, CodeGenError>>()?;
    if runtime.elem_size {
        params.push(word_type.into());
    }
    let function = context.runtime_function(runtime.symbol, routine_type(&params, context))?;
    extend_byte_args(function, context);
    Ok(function)
}

pub(super) fn extend_byte_args<'ctx>(
    function: FunctionValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) {
    // A C caller widens a `uint8_t` argument to 32 bits, and a callee built by clang relies on it,
    // so LLVM must be told to do the same. Parameter 0 is the outcome buffer.
    let zero_extend = context
        .context
        .create_enum_attribute(Attribute::get_named_enum_kind_id("zeroext"), 0);
    for (index, arg) in (1..).zip(function.get_param_iter().skip(1)) {
        let param = arg.get_type();
        if param.is_int_type() && param.into_int_type().get_bit_width() < 32 {
            function.add_attribute(AttributeLoc::Param(index), zero_extend);
        }
    }
}

fn element_type(op: &ResolvedOp) -> Result<&TypeSpec, CodeGenError> {
    match op.owner() {
        TypeSpec::Array(elem) | TypeSpec::Sequence(elem) => Ok(elem),
        owner => Err(CodeGenError::BuildFailed(format!(
            "{op} needs an element size, but {owner} has no element type",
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
        | TypeSpec::Any
        | TypeSpec::Array(_)
        | TypeSpec::Sequence(_)
        | TypeSpec::Record(_)
        | TypeSpec::Oneof(_)
        | TypeSpec::Variant(_)
        | TypeSpec::Struct(_)
        | TypeSpec::Procedure(_)
        | TypeSpec::Iterator(_)
        | TypeSpec::Date
        | TypeSpec::FileName
        | TypeSpec::Istream
        | TypeSpec::Stream
        | TypeSpec::Cluster(_) => 8,
        TypeSpec::Parameter(_) => {
            unreachable!("a formal has dynamic width")
        }
    }
}

/// Encode a value as a 64-bit word: the word runtime functions take for an element, or a cluster
/// value whose rep is `typ`.
pub(super) fn encode_word<'ctx>(
    val: AnyValueEnum<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let word_type = context.context.i64_type();
    let word = match typ {
        // The zero-extension is a no-op for i64 values.
        TypeSpec::Parameter(_)
        | TypeSpec::Int
        | TypeSpec::Bool
        | TypeSpec::Null
        | TypeSpec::Char
        | TypeSpec::Cluster(_) => context
            .builder
            .build_int_z_extend_or_bit_cast(val.into_int_value(), word_type, "word")?
            .as_any_value_enum(),
        TypeSpec::Real => context
            .builder
            .build_bit_cast(val.into_float_value(), word_type, "word")?
            .as_any_value_enum(),
        TypeSpec::String
        | TypeSpec::Any
        | TypeSpec::Array(_)
        | TypeSpec::Sequence(_)
        | TypeSpec::Record(_)
        | TypeSpec::Oneof(_)
        | TypeSpec::Variant(_)
        | TypeSpec::Struct(_)
        | TypeSpec::Procedure(_)
        | TypeSpec::Iterator(_)
        | TypeSpec::Date
        | TypeSpec::FileName
        | TypeSpec::Istream
        | TypeSpec::Stream => context
            .builder
            .build_ptr_to_int(val.into_pointer_value(), word_type, "word")?
            .as_any_value_enum(),
    };
    Ok(word)
}

/// Decode a 64-bit word that `encode_word` made from a value of type `typ`.
pub(super) fn decode_word<'ctx>(
    word: IntValue<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
    let llvm_type = || typ.to_basic_type(context);
    let value = match typ {
        // The truncation is a no-op for i64 values.
        TypeSpec::Parameter(_)
        | TypeSpec::Int
        | TypeSpec::Bool
        | TypeSpec::Null
        | TypeSpec::Char
        | TypeSpec::Cluster(_) => context
            .builder
            .build_int_truncate_or_bit_cast(word, llvm_type().into_int_type(), "value")?
            .into(),
        TypeSpec::Real => context.builder.build_bit_cast(word, llvm_type(), "value")?,
        TypeSpec::String
        | TypeSpec::Any
        | TypeSpec::Array(_)
        | TypeSpec::Sequence(_)
        | TypeSpec::Record(_)
        | TypeSpec::Oneof(_)
        | TypeSpec::Variant(_)
        | TypeSpec::Struct(_)
        | TypeSpec::Procedure(_)
        | TypeSpec::Iterator(_)
        | TypeSpec::Date
        | TypeSpec::FileName
        | TypeSpec::Istream
        | TypeSpec::Stream => context
            .builder
            .build_int_to_ptr(word, llvm_type().into_pointer_type(), "value")?
            .into(),
    };
    Ok(value)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use inkwell::context::Context;

    use super::*;
    use crate::codegen::array_constructor_tests::{
        Call::{Addh, Create},
        run_build, run_module,
    };
    use crate::semantic::builtins::{ARRAY_CREATE, CONSTRUCTOR_ADDH};
    use crate::semantic::sem_tree::{
        Expression, Module, Primary, Procedure, RoutineBody, Statement, TopLevelItem,
    };
    use crate::testing::utils::snapshot_codegen_context;

    fn array(elem: TypeSpec) -> TypeSpec {
        TypeSpec::Array(Arc::new(elem))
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

        @"CLU_v1_proc_build$f7caf9d8de3e9345.value" = constant { ptr, ptr } { ptr @"CLU_v1_proc_build$f7caf9d8de3e9345.word", ptr null }
        @CLU_v1_def_build = constant i8 0

        define i32 @"CLU_v1_proc_build$f7caf9d8de3e9345"(ptr %out) {
        entry:
          %buffer = alloca [1 x i64], align 8
          %status = call i32 @CLU_RT_array_create(ptr %buffer, i64 3, i64 8)
          switch i32 %status, label %call.bad_status [
            i32 0, label %call.ok
            i32 1, label %call.failure
          ]

        call.failure:                                     ; preds = %entry
          %message = load ptr, ptr %buffer, align 8
          store ptr %message, ptr %out, align 8
          ret i32 1

        call.bad_status:                                  ; preds = %entry
          call void @CLU_RT_bad_status(i32 %status)
          unreachable

        call.ok:                                          ; preds = %entry
          %result = load ptr, ptr %buffer, align 8
          %status1 = call i32 @CLU_RT_array_constructor_addh(ptr %buffer, ptr %result, i64 4609434218613702656)
          switch i32 %status1, label %call.bad_status3 [
            i32 0, label %call.ok4
            i32 1, label %call.failure2
          ]

        call.failure2:                                    ; preds = %call.ok
          %message5 = load ptr, ptr %buffer, align 8
          store ptr %message5, ptr %out, align 8
          ret i32 1

        call.bad_status3:                                 ; preds = %call.ok
          call void @CLU_RT_bad_status(i32 %status1)
          unreachable

        call.ok4:                                         ; preds = %call.ok
          %result6 = load ptr, ptr %buffer, align 8
          store ptr %result6, ptr %out, align 8
          ret i32 0
        }

        declare i32 @CLU_RT_array_create(ptr, i64, i64)

        declare void @CLU_RT_bad_status(i32)

        declare i32 @CLU_RT_array_constructor_addh(ptr, ptr, i64)

        define private i32 @"CLU_v1_proc_build$f7caf9d8de3e9345.word"(ptr %out, ptr %inst) {
        entry:
          %status = call i32 @"CLU_v1_proc_build$f7caf9d8de3e9345"(ptr %out)
          ret i32 %status
        }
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
        use crate::semantic::instance::ClusterType;
        use crate::semantic::sem_tree::{Field, Fields, RoutineType};

        let fields = || {
            Arc::new(
                Fields::new(vec![Field {
                    name: "x".to_owned(),
                    typ: TypeSpec::Int,
                }])
                .unwrap(),
            )
        };
        let routine = || {
            Arc::new(RoutineType {
                args: vec![],
                results: vec![],
                signals: vec![],
            })
        };
        let sizes = [
            (TypeSpec::Null, 1),
            (TypeSpec::Bool, 1),
            (TypeSpec::Char, 1),
            (TypeSpec::Int, 8),
            (TypeSpec::Real, 8),
            (TypeSpec::String, 8),
            (TypeSpec::Any, 8),
            (TypeSpec::Date, 8),
            (TypeSpec::FileName, 8),
            (TypeSpec::Istream, 8),
            (TypeSpec::Stream, 8),
            (array(TypeSpec::Int), 8),
            (TypeSpec::Sequence(Arc::new(TypeSpec::Char)), 8),
            (TypeSpec::Record(fields()), 8),
            (TypeSpec::Struct(fields()), 8),
            (TypeSpec::Oneof(fields()), 8),
            (TypeSpec::Variant(fields()), 8),
            (TypeSpec::Procedure(routine()), 8),
            (TypeSpec::Iterator(routine()), 8),
            (
                TypeSpec::Cluster(Arc::new(ClusterType::from("point".to_owned()))),
                8,
            ),
        ];
        for (typ, size) in sizes {
            assert_eq!(element_size(&typ), size, "element size of {typ}");
        }
    }

    #[test]
    #[should_panic(expected = "a formal has dynamic width")]
    fn a_type_parameter_has_no_static_element_size() {
        use crate::semantic::sem_tree::FormalId;

        element_size(&TypeSpec::Parameter(Arc::new(FormalId {
            owner: "set".to_owned(),
            name: "t".to_owned(),
        })));
    }

    #[test]
    fn a_runtime_symbol_declared_with_another_type_is_an_error() {
        let llvm_ctx = Context::create();
        let context = snapshot_codegen_context(&llvm_ctx, "clu_module");
        let wrong = llvm_ctx.i64_type().fn_type(&[], false);
        context.module.add_function(
            "CLU_RT_array_create",
            wrong,
            Some(inkwell::module::Linkage::External),
        );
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
