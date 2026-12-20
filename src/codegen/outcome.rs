//! The status and outcome buffer calling convention from `cluck_internals/exceptions.md`.
//!
//! Every compiled routine is `i32 (ptr %out, <arguments>)`. The result is a status, and `%out`
//! points to the caller's buffer of 8-byte slots, which holds the results of a normal return or
//! the values of a signal.

use std::collections::HashSet;

use inkwell::types::{BasicMetadataTypeEnum, BasicTypeEnum};
use inkwell::values::{
    BasicMetadataValueEnum, BasicValueEnum, FunctionValue, IntValue, PointerValue,
};
use inkwell::AddressSpace;

use super::error::CodeGenError;
use super::expression::{codegen_string_literal, UNDESUGARED_OPERATOR_ERROR};
use super::for_loop::Destination;
use super::typespec::LLVMTypes;
use super::{CodeGenContext, HandlerBinding, HandlerTarget};
use crate::parser::ast;
use crate::semantic::builtins::{Implementation, InlineOp, ResolvedOp, UnionOp};
use crate::semantic::sem_tree::{
    Body, ExceptionSpec, Expression, IteratorTarget, OwnVar, Primary, RoutineBody, Statement,
    TypeSpec, TypedExpression,
};

/// The routine returned normally.
pub(super) const NORMAL: u64 = 0;
/// The routine signalled `failure`, and slot 0 holds the message.
pub(super) const FAILURE: u64 = 1;
/// The routine signalled the first of its declared exceptions in name order. The rest follow.
pub(super) const FIRST_SIGNAL: u64 = 2;

/// Outcome buffer size and names whose reads need an assignment bit.
///
/// This runs over the desugared body, so it sees calls that desugaring adds, such as the ones an
/// array constructor becomes.
pub(super) fn routine_storage(
    cluster_own_vars: &[OwnVar],
    body: &RoutineBody,
    context: &CodeGenContext<'_>,
) -> Result<(u32, HashSet<String>), CodeGenError> {
    let mut sizer = BufferSizer {
        slots: 0,
        checked: HashSet::new(),
        context,
    };
    for init in cluster_own_vars
        .iter()
        .chain(&body.own_vars)
        .filter_map(|own_var| own_var.init.as_ref())
    {
        sizer.statement(init)?;
    }
    sizer.statements(&body.statements)?;
    Ok((sizer.slots, sizer.checked))
}

pub(super) fn body_storage(
    body: &Body,
    context: &CodeGenContext<'_>,
) -> Result<(u32, HashSet<String>), CodeGenError> {
    let mut sizer = BufferSizer {
        slots: 0,
        checked: HashSet::new(),
        context,
    };
    sizer.body(body)?;
    Ok((sizer.slots, sizer.checked))
}

struct BufferSizer<'a, 'ctx> {
    slots: u32,
    checked: HashSet<String>,
    context: &'a CodeGenContext<'ctx>,
}

impl BufferSizer<'_, '_> {
    /// Every call needs a slot for `failure`'s message, and one for each of the callee's results
    /// or for each value of whichever of its exceptions carries the most.
    fn call(&mut self, values: usize) -> Result<(), CodeGenError> {
        self.slots = self.slots.max(slots_for(values)?);
        Ok(())
    }

    /// Like code generation, this stops at the first statement that terminates, since nothing
    /// after it is emitted.
    fn statements(&mut self, statements: &[Statement]) -> Result<(), CodeGenError> {
        for statement in statements {
            self.statement(statement)?;
            if statement.terminates() {
                break;
            }
        }
        Ok(())
    }

    fn body(&mut self, body: &Body) -> Result<(), CodeGenError> {
        self.statements(&body.statements)
    }

    fn statement(&mut self, statement: &Statement) -> Result<(), CodeGenError> {
        match statement {
            Statement::Return(exps)
            | Statement::Signal { values: exps, .. }
            | Statement::Exit { values: exps, .. } => self.expressions(exps),
            Statement::Yield(exps) => {
                if !exps.is_empty() {
                    self.slots = self.slots.max(slots_for(exps.len())?);
                }
                self.expressions(exps)
            }
            Statement::Except {
                statement,
                handlers,
                others,
            } => {
                self.statement(statement)?;
                for handler in handlers {
                    self.body(&handler.body)?;
                }
                if let Some(others) = others {
                    self.body(&others.body)?;
                }
                Ok(())
            }
            Statement::InitializeVariable { exp, .. } | Statement::Assign { exp, .. } => {
                self.expression(exp)
            }
            Statement::MultiAssign { exps, .. } => self.expressions(exps),
            Statement::MultiAssignInvocation { target, args, .. } => self.invocation(target, args),
            Statement::MultiAssignBuiltinCall { op, args, .. } => self.builtin(op, args),
            Statement::DeclInit { assign, .. } => self.statement(assign),
            Statement::Decl { .. } | Statement::Break | Statement::Continue => Ok(()),
            Statement::If {
                condition,
                then,
                else_,
            } => {
                self.expression(condition)?;
                self.body(then)?;
                else_.iter().try_for_each(|e| self.body(e))
            }
            Statement::For {
                iterator,
                args,
                body,
                ..
            } => {
                // The callback has its own buffer, but may check a captured variable.
                let parent_slots = self.slots;
                self.body(body)?;
                self.slots = parent_slots;
                if let IteratorTarget::Indirect(value) = iterator {
                    self.expression(value)?;
                }
                let signature = self.context.iterator_signature(iterator)?;
                self.call(
                    signature
                        .signals
                        .iter()
                        .map(|s| s.types.len())
                        .max()
                        .unwrap_or(0),
                )?;
                self.expressions(args)
            }
            Statement::TagCase {
                subject,
                arms,
                others,
            } => {
                self.expression(subject)?;
                arms.iter().try_for_each(|arm| self.body(&arm.body))?;
                others.iter().try_for_each(|body| self.body(body))
            }
            Statement::While { condition, body } => {
                self.expression(condition)?;
                self.body(body)
            }
            Statement::Block(body) => self.body(body),
            Statement::Invocation { target, args } => self.invocation(target, args),
            Statement::BuiltinCall { op, args } => self.builtin(op, args),
        }
    }

    fn expressions(&mut self, exps: &[TypedExpression]) -> Result<(), CodeGenError> {
        exps.iter().try_for_each(|e| self.expression(e))
    }

    fn expression(&mut self, exp: &TypedExpression) -> Result<(), CodeGenError> {
        match &exp.exp {
            Expression::Primary(primary) => self.primary(primary),
            Expression::BinaryExp {
                op: ast::BinaryOp::Cand | ast::BinaryOp::Cor,
                left,
                right,
            } => {
                self.expression(left)?;
                self.expression(right)
            }
            Expression::Up(value) | Expression::Down(value) => self.expression(value),
            Expression::ToAny(value) => {
                self.call(1)?;
                self.expression(value)
            }
            Expression::UnaryExp { .. } | Expression::BinaryExp { .. } => Err(
                CodeGenError::BuildFailed(UNDESUGARED_OPERATOR_ERROR.to_owned()),
            ),
        }
    }

    fn primary(&mut self, primary: &Primary) -> Result<(), CodeGenError> {
        match primary {
            Primary::Indirect(value) => self.expression(value),
            Primary::Required(_) => Ok(()),
            Primary::BuiltinRef(op) if op.owner().shared_node().is_some() => self.call(1),
            Primary::Instance(_) | Primary::Force(_) => self.call(1),
            Primary::Parameter(_) | Primary::RoutineRef(_) | Primary::BuiltinRef(_) => Ok(()),
            Primary::Nil
            | Primary::BoolLiteral(_)
            | Primary::IntLiteral(_)
            | Primary::RealLiteral(_)
            | Primary::CharLiteral(_)
            | Primary::StringLiteral(_)
            | Primary::Identifier(_) => Ok(()),
            Primary::CheckedIdentifier(name) => {
                self.checked.insert(name.clone());
                self.call(1)
            }
            Primary::Invocation { target, args } => self.invocation(target, args),
            Primary::BuiltinCall { op, args } => self.builtin(op, args),
            Primary::ChainedCall { op, first, rest } => {
                self.builtin(op, &[])?;
                self.expression(first)?;
                self.expressions(rest)
            }
            Primary::ArrayConstructor { .. } => Err(CodeGenError::BuildFailed(
                "array constructor reached codegen without being desugared".to_owned(),
            )),
            Primary::SequenceConstructor { .. } => Err(CodeGenError::BuildFailed(
                "sequence constructor reached codegen without being desugared".to_owned(),
            )),
            Primary::FieldConstructor { typ, fields } => {
                if !matches!(typ, TypeSpec::Record(_) | TypeSpec::Struct(_)) {
                    return Err(CodeGenError::BuildFailed(
                        "field constructor target must be a record or struct".to_owned(),
                    ));
                }
                // The constructor calls its runtime allocator, which returns one pointer result.
                self.call(1)?;
                for field in fields {
                    self.expression(&field.value)?;
                }
                Ok(())
            }
        }
    }

    /// Runtime calls, generated helpers and inline union constructors need an outcome buffer.
    ///
    /// Peels receiver-first built-in call chains iteratively to stay stack-safe on deep chains.
    fn builtin<'a>(
        &mut self,
        mut op: &'a ResolvedOp,
        mut args: &'a [TypedExpression],
    ) -> Result<(), CodeGenError> {
        let mut rest_stack = Vec::new();
        loop {
            if matches!(
                op.op().implementation,
                Implementation::Runtime(_)
                    | Implementation::Helper(_)
                    | Implementation::Inline(InlineOp::Union(UnionOp::Make))
            ) {
                let max_signal_values = op
                    .signals()
                    .map(|(_, types)| types.len())
                    .max()
                    .unwrap_or(0);
                self.call(op.returns().len().max(max_signal_values))?;
            }
            if let [first, rest @ ..] = args {
                if let Expression::Primary(Primary::BuiltinCall {
                    op: inner_op,
                    args: inner_args,
                }) = &first.exp
                {
                    rest_stack.push(rest);
                    op = inner_op;
                    args = inner_args;
                    continue;
                }
            }
            self.expressions(args)?;
            break;
        }
        while let Some(rest) = rest_stack.pop() {
            self.expressions(rest)?;
        }
        Ok(())
    }

    fn invocation(
        &mut self,
        target: &Primary,
        args: &[TypedExpression],
    ) -> Result<(), CodeGenError> {
        self.primary(target)?;
        let signature = self.context.proc_signature(target)?;
        self.call(signature.results.len().max(signature.max_signal_values()))?;
        self.expressions(args)
    }
}

/// The slots that a call passing back `values` values needs, counting `failure`'s message.
pub(super) fn slots_for(values: usize) -> Result<u32, CodeGenError> {
    let values = u32::try_from(values)
        .map_err(|_| CodeGenError::BuildFailed("too many values in an outcome".to_owned()))?;
    Ok(values.max(1))
}

/// The address of slot `index` in a buffer or record/struct object.
pub(super) fn slot<'ctx>(
    buffer: PointerValue<'ctx>,
    index: u32,
    context: &CodeGenContext<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    if index == 0 {
        return Ok(buffer);
    }
    let i64_type = context.context.i64_type();
    // SAFETY: the buffer is sized so that every slot a routine writes or reads is inside it.
    Ok(unsafe {
        context.builder.build_in_bounds_gep(
            i64_type,
            buffer,
            &[i64_type.const_int(index.into(), false)],
            "slot",
        )?
    })
}

/// `bool` and `null` are `i1` in registers but a byte in a slot, since only an `i1` store
/// defines an `i1` load and C never makes one.
fn is_byte_flag(typ: &TypeSpec) -> bool {
    matches!(typ, TypeSpec::Bool | TypeSpec::Null)
}

/// Store a value of type `typ` at the start of slot `index`.
pub(super) fn store_slot<'ctx>(
    buffer: PointerValue<'ctx>,
    index: u32,
    value: BasicValueEnum<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let address = slot(buffer, index, context)?;
    if let TypeSpec::Parameter(id) = typ {
        super::instance::access(address, id, Some(value.into_int_value()), context)?;
        return Ok(());
    }
    let value: BasicValueEnum = if is_byte_flag(typ) {
        context
            .builder
            .build_int_z_extend(value.into_int_value(), context.context.i8_type(), "byte")?
            .into()
    } else {
        value
    };
    context.builder.build_store(address, value)?;
    Ok(())
}

/// Load a value of type `typ` from the start of slot `index`.
pub(super) fn load_slot<'ctx>(
    buffer: PointerValue<'ctx>,
    index: u32,
    typ: &TypeSpec,
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
    let address = slot(buffer, index, context)?;
    if let TypeSpec::Parameter(id) = typ {
        return Ok(super::instance::access(address, id, None, context)?.into());
    }
    if is_byte_flag(typ) {
        let byte = context
            .builder
            .build_load(context.context.i8_type(), address, "byte")?
            .into_int_value();
        return Ok(context
            .builder
            .build_int_compare(
                inkwell::IntPredicate::NE,
                byte,
                context.context.i8_type().const_zero(),
                "flag",
            )?
            .into());
    }
    Ok(context
        .builder
        .build_load(typ.to_basic_type(context), address, name)?)
}

/// The LLVM type of a routine with these arguments.
pub(super) fn routine_type<'ctx>(
    args: &[BasicTypeEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> inkwell::types::FunctionType<'ctx> {
    let mut params: Vec<BasicMetadataTypeEnum> =
        vec![context.context.ptr_type(AddressSpace::default()).into()];
    params.extend(args.iter().map(|&arg| BasicMetadataTypeEnum::from(arg)));
    context.context.i32_type().fn_type(&params, false)
}

/// The constant message of the `failure` that an unhandled exception `name` becomes.
pub(super) fn unhandled_message<'ctx>(
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> BasicValueEnum<'ctx> {
    let message = format!("unhandled exception: {name}");
    codegen_string_literal(message.as_bytes(), context)
        .into_pointer_value()
        .into()
}

/// The buffer for the current function's results and exceptions.
pub(super) fn caller_buffer<'ctx>(
    context: &CodeGenContext<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    if let Some(body) = &context.function.borrow().for_body {
        return Ok(body.out);
    }
    match context.current_function()?.get_first_param() {
        Some(BasicValueEnum::PointerValue(out)) => Ok(out),
        _ => Err(CodeGenError::BuildFailed(
            "routine has no outcome buffer".to_owned(),
        )),
    }
}

/// The body function and environment pointers passed to the current iterator.
pub(super) fn yield_target<'ctx>(
    context: &CodeGenContext<'ctx>,
) -> Result<(PointerValue<'ctx>, PointerValue<'ctx>), CodeGenError> {
    context.function.borrow().yield_target.ok_or_else(|| {
        CodeGenError::BuildFailed("iterator has no body callback and environment".to_owned())
    })
}

/// Return from the current routine with `status`.
pub(super) fn return_status(status: u64, context: &CodeGenContext<'_>) -> Result<(), CodeGenError> {
    if context.function.borrow().for_body.is_some() {
        return Destination::Return(status).branch(context);
    }
    let status = context.context.i32_type().const_int(status, false);
    context.builder.build_return(Some(&status))?;
    Ok(())
}

/// Verify that a `when` handler's bound variables match the exception's value types.
/// `(*)` and `others` handlers ignore carried values and do not require matching types.
fn check_handler_types(
    name: &str,
    exception_types: &[TypeSpec],
    handler: &HandlerTarget<'_>,
) -> Result<(), CodeGenError> {
    let HandlerBinding::Values(vars) = &handler.binding else {
        return Ok(());
    };
    if !vars.iter().map(|(_, typ)| typ).eq(exception_types) {
        return Err(CodeGenError::BuildFailed(format!(
            "when handler for '{name}' vars don't match exception types"
        )));
    }
    Ok(())
}

/// Raise failure before reading an unset value, continuing only on the assigned path.
pub(super) fn require_initialized<'ctx>(
    context: &CodeGenContext<'ctx>,
    assigned: IntValue<'ctx>,
) -> Result<(), CodeGenError> {
    let handler = context.resolve_handler("failure");
    let buffer = if let Some(handler) = &handler {
        check_handler_types("failure", &[TypeSpec::String], handler)?;
        context.outcome_buffer()?
    } else {
        caller_buffer(context)?
    };
    let function = context.current_function()?;
    let failure = context
        .context
        .append_basic_block(function, "uninitialized");
    let ready = context.context.append_basic_block(function, "initialized");
    context
        .builder
        .build_conditional_branch(assigned, ready, failure)?;
    context.builder.position_at_end(failure);
    let message = codegen_string_literal(b"uninitialized variable", context)
        .into_pointer_value()
        .into();
    store_slot(buffer, 0, message, &TypeSpec::String, context)?;
    if let Some(handler) = handler {
        emit_handler_landing(Some(buffer), "failure", &handler, context)?;
    } else {
        return_status(FAILURE, context)?;
    }
    context.builder.position_at_end(ready);
    Ok(())
}

/// Return `failure(message)` to the current routine's caller.
fn return_failure<'ctx>(
    message: BasicValueEnum<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    store_slot(
        caller_buffer(context)?,
        0,
        message,
        &TypeSpec::String,
        context,
    )?;
    return_status(FAILURE, context)
}

/// Emit a landing block that binds an exception's payload (values or name) and branches to the
/// handler body.
fn emit_handler_landing<'ctx>(
    buffer: Option<PointerValue<'ctx>>,
    exception_name: &str,
    handler: &HandlerTarget<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    match &handler.binding {
        HandlerBinding::Values(vars) => {
            if !vars.is_empty() {
                let buffer = buffer.ok_or_else(|| {
                    CodeGenError::BuildFailed(format!(
                        "handler for '{exception_name}' expects values without an outcome buffer"
                    ))
                })?;
                for (slot_index, (var_ptr, var_typ)) in (0u32..).zip(vars) {
                    let value = load_slot(buffer, slot_index, var_typ, "signal_value", context)?;
                    context.builder.build_store(*var_ptr, value)?;
                }
            }
        }
        HandlerBinding::Name(var_ptr) => {
            let name_literal =
                codegen_string_literal(exception_name.as_bytes(), context).into_pointer_value();
            context.builder.build_store(*var_ptr, name_literal)?;
        }
        HandlerBinding::Ignore => {}
    }
    Destination::Handler(handler.body_block).branch(context)
}

/// Branch to a handler for `signal`, or fail with `unhandled exception: <signal>`, when
/// `condition` is true, and continue in a new block `{label}.ok` otherwise.
pub(super) fn raise_if<'ctx>(
    context: &CodeGenContext<'ctx>,
    condition: IntValue<'ctx>,
    signal: &str,
    label: &str,
) -> Result<(), CodeGenError> {
    let handler = context.resolve_handler(signal);
    if let Some(ref handler) = handler {
        check_handler_types(signal, &[], handler)?;
    } else {
        caller_buffer(context)?;
    }
    let function = context.current_function()?;
    let raise_bb = context.context.append_basic_block(function, label);
    let continue_bb = context
        .context
        .append_basic_block(function, &format!("{label}.ok"));
    context
        .builder
        .build_conditional_branch(condition, raise_bb, continue_bb)?;

    context.builder.position_at_end(raise_bb);
    if let Some(ref handler) = handler {
        emit_handler_landing(None, signal, handler, context)?;
    } else {
        return_failure(unhandled_message(signal, context), context)?;
    }

    context.builder.position_at_end(continue_bb);
    Ok(())
}

pub(super) enum Callee<'ctx> {
    Direct(FunctionValue<'ctx>),
    Indirect(inkwell::types::FunctionType<'ctx>, PointerValue<'ctx>),
}

impl<'ctx> From<FunctionValue<'ctx>> for Callee<'ctx> {
    fn from(value: FunctionValue<'ctx>) -> Self {
        Self::Direct(value)
    }
}

/// Call a routine under the convention, passing the current routine's buffer, and dispatch on
/// its status. The builder continues in the block for a normal return, where the results are in
/// the buffer, which this returns.
///
/// `signals` are the callee's exceptions, sorted by name. Each exception (including `failure`)
/// resolves against the enclosing `except` handlers from innermost to outermost; any exception with
/// no matching `when` handler reaches the routine's implicit handler (§12.2), which passes
/// `failure` to its caller unchanged and turns each declared signal into
/// `failure("unhandled exception: <name>")`.
pub(super) fn call_routine<'ctx>(
    function: impl Into<Callee<'ctx>>,
    args: &[BasicMetadataValueEnum<'ctx>],
    signals: &[ExceptionSpec],
    context: &CodeGenContext<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    let buffer = context.outcome_buffer()?;
    let failure_handler = context.resolve_handler("failure");
    if let Some(ref handler) = failure_handler {
        check_handler_types("failure", &[TypeSpec::String], handler)?;
    }
    let signal_handlers = signals
        .iter()
        .map(|exception| {
            let handler = context.resolve_handler(&exception.name);
            if let Some(ref handler) = handler {
                check_handler_types(&exception.name, &exception.types, handler)?;
            }
            Ok(handler)
        })
        .collect::<Result<Vec<_>, CodeGenError>>()?;

    let bad_status_function = context.bad_status_function()?;
    let current = context.current_function()?;

    let mut call_args = vec![buffer.into()];
    call_args.extend_from_slice(args);
    let status = match function.into() {
        Callee::Direct(function) => context.builder.build_call(function, &call_args, "status")?,
        Callee::Indirect(typ, pointer) => context
            .builder
            .build_indirect_call(typ, pointer, &call_args, "status")?,
    }
    .try_as_basic_value()
    .basic()
    .ok_or_else(|| CodeGenError::BuildFailed("routine returned no status".to_owned()))?
    .into_int_value();

    let failure_bb = context.context.append_basic_block(current, "call.failure");
    let bad_status_bb = context
        .context
        .append_basic_block(current, "call.bad_status");
    let signal_bbs = signals
        .iter()
        .zip(&signal_handlers)
        .map(|(exception, handler)| {
            let label = if handler.is_some() {
                format!("call.{}", exception.name)
            } else {
                format!("call.unhandled.{}", exception.name)
            };
            context.context.append_basic_block(current, &label)
        })
        .collect::<Vec<_>>();
    let ok_bb = context.context.append_basic_block(current, "call.ok");
    let i32_type = context.context.i32_type();
    let mut cases = vec![
        (i32_type.const_int(NORMAL, false), ok_bb),
        (i32_type.const_int(FAILURE, false), failure_bb),
    ];
    cases.extend(
        (FIRST_SIGNAL..)
            .zip(&signal_bbs)
            .map(|(status, &block)| (i32_type.const_int(status, false), block)),
    );
    context
        .builder
        .build_switch(status, bad_status_bb, &cases)?;

    for ((exception, handler), &block) in signals.iter().zip(&signal_handlers).zip(&signal_bbs) {
        context.builder.position_at_end(block);
        if let Some(handler) = handler {
            emit_handler_landing(Some(buffer), &exception.name, handler, context)?;
        } else {
            return_failure(unhandled_message(&exception.name, context), context)?;
        }
    }

    context.builder.position_at_end(failure_bb);
    if let Some(ref handler) = failure_handler {
        emit_handler_landing(Some(buffer), "failure", handler, context)?;
    } else {
        let message = load_slot(buffer, 0, &TypeSpec::String, "message", context)?;
        return_failure(message, context)?;
    }

    context.builder.position_at_end(bad_status_bb);
    context
        .builder
        .build_call(bad_status_function, &[status.into()], "")?;
    context.builder.build_unreachable()?;

    context.builder.position_at_end(ok_bb);
    Ok(buffer)
}
