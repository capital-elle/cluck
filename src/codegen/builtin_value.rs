//! Built-in routine values (§10.3): the records of built-in operations, and the entries they
//! point to. An iterator's entry adapts its libcluck function. A procedure's entry calls the
//! operation and re-signals its exceptions.

use inkwell::module::Linkage;
use inkwell::values::{FunctionValue, GlobalValue};

use super::error::CodeGenError;
use super::module::{signature_type, RoutineDef};
use super::routine_value::{define_record, emit_adapter, entry_type, routine_record};
use super::{CodeGenContext, Outputs, Signature};
use crate::semantic::builtins::{Implementation, ResolvedOp};
use crate::semantic::sem_tree::{
    Body, Decl, Expression, HandlerArgs, Primary, RoutineBody, Statement, TypedExpression,
    WhenHandler,
};

pub(super) fn iterator_signature(op: &ResolvedOp) -> Result<Signature, CodeGenError> {
    if !matches!(op.op().implementation, Implementation::Iterator(_)) {
        return Err(CodeGenError::UnsupportedType);
    }
    Ok(Signature {
        args: op.args().to_vec(),
        outputs: Outputs::Yields(op.returns().to_vec()),
        signals: vec![],
    })
}

/// The libcluck function that implements the built-in iterator `op`.
pub(super) fn iterator_function<'ctx>(
    op: &ResolvedOp,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let Implementation::Iterator(symbol) = op.op().implementation else {
        return Err(CodeGenError::UnsupportedType);
    };
    context.runtime_function(symbol, signature_type(&iterator_signature(op)?, context))
}

/// The record of `op`, emitting it first if the module doesn't have it yet.
///
/// Every module that uses the operation as a value emits its record as `linkonce_odr`. The linker
/// keeps one, so the operation has one record in the program.
pub(super) fn builtin_record<'ctx>(
    op: &ResolvedOp,
    context: &CodeGenContext<'ctx>,
) -> Result<GlobalValue<'ctx>, CodeGenError> {
    let symbol = op
        .entry_symbol()
        .ok_or_else(|| CodeGenError::BuildFailed(format!("{op} has too large a type")))?;
    if let Some(record) = context.module.get_global(&format!("{symbol}.value")) {
        return Ok(record);
    }
    let name = format!("{symbol}.word");
    let entry = match op.op().implementation {
        Implementation::Iterator(_) => {
            let function = iterator_function(op, context)?;
            emit_adapter(&name, function, &iterator_signature(op)?, context)?
        }
        _ => emit_procedure_entry(op, &name, context)?,
    };
    let record = routine_record(&symbol, context);
    define_record(record, entry, context);
    record.set_linkage(Linkage::LinkOnceODR);
    // Sharing a COMDAT makes the linker drop a duplicate record's entry along with it. Mach-O has
    // no COMDATs. Its linker merges weak definitions, and leaves the extra entries unused.
    if !context
        .module
        .get_triple()
        .as_str()
        .to_string_lossy()
        .contains("-apple-")
    {
        let name = record.get_name().to_string_lossy();
        let comdat = context.module.get_or_insert_comdat(&name);
        record.set_comdat(comdat);
        entry.as_global_value().set_comdat(comdat);
    }
    Ok(record)
}

fn emit_procedure_entry<'ctx>(
    op: &ResolvedOp,
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let signature = op.routine_type();
    // No built-in operation returns more than one result.
    if signature.results.len() > 1 {
        return Err(CodeGenError::Unimplemented);
    }
    let arg_list: Vec<Decl> = (1..)
        .zip(&signature.args)
        .map(|(i, typ)| Decl {
            names: vec![format!("arg.{i}")],
            typ: typ.clone(),
            abstract_typ: None,
        })
        .collect();
    let args = arg_list
        .iter()
        .map(|decl| TypedExpression {
            typ: decl.typ.clone(),
            exp: Expression::Primary(Primary::Identifier(decl.names[0].clone())),
        })
        .collect();
    let call = match signature.results.first() {
        None => Statement::BuiltinCall {
            op: op.clone(),
            args,
        },
        Some(result) => Statement::Return(vec![TypedExpression {
            typ: result.clone(),
            exp: Expression::Primary(Primary::BuiltinCall {
                op: op.clone(),
                args,
            }),
        }]),
    };
    let statement = if signature.signals.is_empty() {
        call
    } else {
        Statement::Except {
            statement: Box::new(call),
            handlers: signature.signals.iter().map(resignal).collect(),
            others: None,
        }
    };
    let body = RoutineBody {
        own_vars: vec![],
        statements: vec![statement],
    };

    let typ = entry_type(false, arg_list.len(), context);
    let function = context
        .module
        .add_function(name, typ, Some(Linkage::Private));
    let params = ["out", "inst"].into_iter();
    let params = params.chain(arg_list.iter().map(|decl| decl.names[0].as_str()));
    for (param, name) in function.get_param_iter().zip(params) {
        param.set_name(name);
    }
    let routine = RoutineDef {
        name,
        word_args: true,
        parameters: &[],
        arg_list: &arg_list,
        returns: &signature.results,
        signals: &signature.signals,
        body: &body,
    };
    if let Err(error) = routine.codegen(function, None, context) {
        // SAFETY: emitting the routine restored the builder, and nothing has used the function.
        unsafe { function.delete() };
        return Err(error);
    }
    Ok(function)
}

/// `when name(values): signal name(values)`
fn resignal(signal: &crate::semantic::sem_tree::ExceptionSpec) -> WhenHandler {
    let vars: Vec<(String, _)> = (1..)
        .zip(&signal.types)
        .map(|(i, typ)| (format!("value.{i}"), typ.clone()))
        .collect();
    let values = vars
        .iter()
        .map(|(name, typ)| TypedExpression {
            typ: typ.clone(),
            exp: Expression::Primary(Primary::Identifier(name.clone())),
        })
        .collect();
    WhenHandler {
        names: vec![signal.name.clone()],
        args: HandlerArgs::Vars(vars),
        body: Body {
            statements: vec![Statement::Signal {
                name: signal.name.clone(),
                values,
            }],
        },
    }
}
