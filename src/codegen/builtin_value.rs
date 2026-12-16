//! Built-in routine values (§10.3). Iterators already use the CLU calling convention.
//! Procedures need an entry point that calls the operation and re-signals its exceptions.

use inkwell::module::Linkage;
use inkwell::values::FunctionValue;

use super::error::CodeGenError;
use super::module::RoutineDef;
use super::outcome::routine_type;
use super::typespec::LLVMTypes;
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

/// The entry point of `op`, emitting it first if the module doesn't have it yet.
///
/// Each module emits a `linkonce_odr` copy of a built-in procedure. The linker keeps one, so
/// the operation has one address in the program. Nothing may mark it `unnamed_addr`, which would
/// let distinct operations with identical code share an address.
pub(super) fn entry_point<'ctx>(
    op: &ResolvedOp,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    if let Implementation::Iterator(symbol) = op.op().implementation {
        let signature = iterator_signature(op)?;
        return context
            .runtime_function(symbol, super::module::signature_type(&signature, context));
    }
    let symbol = op
        .entry_symbol()
        .ok_or_else(|| CodeGenError::BuildFailed(format!("{op} has too large a type")))?;
    let signature = op.routine_type();
    let types: Vec<_> = signature
        .args
        .iter()
        .map(|typ| typ.to_basic_type(context))
        .collect();
    let typ = routine_type(&types, context);
    if let Some(function) = context.module.get_function(&symbol) {
        if function.get_type() != typ || function.get_first_basic_block().is_none() {
            return Err(CodeGenError::SymbolAlreadyDefined(symbol));
        }
        return Ok(function);
    }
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

    let function = context
        .module
        .add_function(&symbol, typ, Some(Linkage::LinkOnceODR));
    let names = std::iter::once("out").chain(arg_list.iter().map(|decl| decl.names[0].as_str()));
    for (param, name) in function.get_param_iter().zip(names) {
        param.set_name(name);
    }
    let routine = RoutineDef {
        name: &symbol,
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
    // Mach-O has no COMDATs. Its linker merges weak definitions instead.
    if !context
        .module
        .get_triple()
        .as_str()
        .to_string_lossy()
        .contains("-apple-")
    {
        let comdat = context.module.get_or_insert_comdat(&symbol);
        function.as_global_value().set_comdat(comdat);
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
