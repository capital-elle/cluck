//! Built-in routine values (§10.3): the records of built-in operations, and the entries they
//! point to. An iterator's entry adapts its libcluck function. A procedure's entry calls the
//! operation and re-signals its exceptions.

use inkwell::module::Linkage;
use inkwell::values::{FunctionValue, GlobalValue};

use super::error::CodeGenError;
use super::module::{signature_type, RoutineDef};
use super::routine_value::{define_record, emit_adapter, entry_type, routine_record};
use super::{CodeGenContext, Outputs, Signature};
use crate::semantic::builtins::{Implementation, OpType, ResolvedOp};
use crate::semantic::sem_tree::{
    Body, Decl, Expression, FormalId, HandlerArgs, Parameter, Primary, RoutineBody, Statement,
    TypeSpec, TypedExpression, WhenHandler,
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
/// The linker keeps one `linkonce_odr` record per primitive operation across all modules.
pub(super) fn primitive_record<'ctx>(
    op: &ResolvedOp,
    context: &CodeGenContext<'ctx>,
) -> Result<GlobalValue<'ctx>, CodeGenError> {
    let symbol = format!("CLU_v1_builtin_{}${}", op.owner(), op.op().name);
    if let Some(record) = context.module.get_global(&format!("{symbol}.value")) {
        return Ok(record);
    }
    let name = format!("{symbol}.word");
    let entry = match op.op().implementation {
        Implementation::Iterator(_) => {
            let function = iterator_function(op, context)?;
            emit_adapter(&name, function, &iterator_signature(op)?, context)?
        }
        _ => emit_procedure_entry(op, &name, &[], context)?,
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
    parameters: &[Parameter],
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let signature = op.routine_type();
    if signature.results.len() > 1 {
        // Both callers use the same result slots. Adapt the word arguments and
        // let the runtime write directly into the caller's buffer.
        let Implementation::Runtime(runtime) = op.op().implementation else {
            return Err(CodeGenError::UnsupportedType);
        };
        if runtime.elem_size || op.op().args.contains(&OpType::Elem) {
            return Err(CodeGenError::Unimplemented);
        }
        let function = super::builtin::runtime_function(op, runtime, context)?;
        let signature = Signature {
            args: signature.args,
            outputs: Outputs::Returns(signature.results),
            signals: signature.signals,
        };
        return emit_adapter(name, function, &signature, context);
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
        parameters,
        has_operations: false,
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

// Non-callback collection entries can use the same typed operation emitters as
// direct calls. Bind the element descriptor as the adapter's sole parameter.
pub(super) fn shared_entry<'c>(
    op: &ResolvedOp,
    name: &str,
    c: &CodeGenContext<'c>,
) -> Result<FunctionValue<'c>, CodeGenError> {
    use crate::semantic::builtins::{ComponentOp, HelperOp, InlineOp, UnionOp};
    use std::sync::Arc;
    let tagged = matches!(op.owner(), TypeSpec::Oneof(_) | TypeSpec::Variant(_));
    let symbol = match op.op().implementation {
        Implementation::Collection { symbol, .. } => symbol,
        Implementation::Helper(HelperOp::Compare(_)) if tagged => "CLU_RT_tagged_compare",
        Implementation::Helper(HelperOp::Copy) if tagged => "CLU_RT_tagged_copy",
        Implementation::Helper(HelperOp::Compare(_)) => "CLU_RT_fields_compare",
        Implementation::Helper(HelperOp::Copy) => "CLU_RT_fields_copy",
        Implementation::Helper(HelperOp::Replace) => "CLU_RT_fields_replace",
        Implementation::Helper(HelperOp::ShallowCopy) => "CLU_RT_shallow_copy",
        Implementation::Inline(InlineOp::Component(ComponentOp::Get)) => "CLU_RT_fields_get",
        Implementation::Inline(InlineOp::Component(ComponentOp::Set)) => "CLU_RT_fields_set",
        Implementation::Inline(InlineOp::Union(UnionOp::Make)) => "CLU_RT_tagged_make",
        Implementation::Inline(InlineOp::Union(UnionOp::Change)) => "CLU_RT_tagged_change",
        Implementation::Inline(InlineOp::Union(UnionOp::Is)) => "CLU_RT_tagged_is",
        Implementation::Inline(InlineOp::Union(UnionOp::Value)) => "CLU_RT_tagged_value",
        Implementation::Iterator(_) => {
            return emit_adapter(name, iterator_function(op, c)?, &iterator_signature(op)?, c)
        }
        Implementation::Runtime(_) => {
            let id = Arc::new(FormalId {
                owner: name.into(),
                name: "element".into(),
            });
            let element = Arc::new(TypeSpec::Parameter(id.clone()));
            let owner = match op.owner() {
                TypeSpec::Array(_) => TypeSpec::Array(element),
                TypeSpec::Sequence(_) => TypeSpec::Sequence(element),
                _ => return Err(CodeGenError::UnsupportedType),
            };
            let shared = ResolvedOp::new(op.op(), owner).ok_or(CodeGenError::UnsupportedType)?;
            return emit_procedure_entry(&shared, name, &[Parameter::Type(id)], c);
        }
        Implementation::Inline(_) => return emit_procedure_entry(op, name, &[], c),
    };
    c.runtime_function(symbol, entry_type(false, op.args().len(), c))
}
