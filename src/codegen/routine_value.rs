//! Procedure and iterator values (see "Calling conventions and routine values" in
//! `cluck_internals/type-parameters.md`).
//!
//! A routine value points to a constant `{entry, inst}` record. A routine has one record in the
//! whole program, so comparing two values compares addresses. `entry` takes `inst` and then every
//! argument as a word, so a caller needs to know only the routine's signature.

use inkwell::module::Linkage;
use inkwell::types::{BasicTypeEnum, FunctionType, StructType};
use inkwell::values::{BasicMetadataValueEnum, FunctionValue, GlobalValue, PointerValue};
use inkwell::AddressSpace;

use super::builtin::decode_word;
use super::error::CodeGenError;
use super::outcome::{routine_type, Callee};
use super::{CodeGenContext, Outputs, Signature};
use crate::semantic::sem_tree::{LinkTarget, TypeSpec};

fn record_type<'ctx>(context: &CodeGenContext<'ctx>) -> StructType<'ctx> {
    let ptr = context.context.ptr_type(AddressSpace::default());
    context
        .context
        .struct_type(&[ptr.into(), ptr.into()], false)
}

/// The type of an entry that takes `args` arguments: `i32 (ptr %out, ptr %inst, i64...)`, or
/// `i32 (ptr %out, ptr %body, ptr %env, ptr %inst, i64...)` for an iterator.
pub(super) fn entry_type<'ctx>(
    is_iterator: bool,
    args: usize,
    context: &CodeGenContext<'ctx>,
) -> FunctionType<'ctx> {
    let ptr = BasicTypeEnum::from(context.context.ptr_type(AddressSpace::default()));
    let mut params = vec![ptr; if is_iterator { 3 } else { 1 }];
    params.resize(params.len() + args, context.context.i64_type().into());
    routine_type(&params, context)
}

/// Load what a call through a routine value of type `typ` needs: the entry to call, and the
/// instance to pass it.
pub(super) fn load_callee<'ctx>(
    value: PointerValue<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<(Callee<'ctx>, PointerValue<'ctx>), CodeGenError> {
    let entry_type = match typ {
        TypeSpec::Procedure(routine) => entry_type(false, routine.args.len(), context),
        TypeSpec::Iterator(routine) => entry_type(true, routine.args.len(), context),
        _ => return Err(CodeGenError::UnsupportedType),
    };
    let ptr = context.context.ptr_type(AddressSpace::default());
    let builder = &context.builder;
    let entry = builder.build_load(ptr, value, "entry")?;
    let address = builder.build_struct_gep(record_type(context), value, 1, "inst.address")?;
    let inst = builder.build_load(ptr, address, "inst")?;
    Ok((
        Callee::Indirect(entry_type, entry.into_pointer_value()),
        inst.into_pointer_value(),
    ))
}

pub(super) fn named_record<'ctx>(
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> Result<GlobalValue<'ctx>, CodeGenError> {
    let routines = context.routines.borrow();
    let routine = routines
        .get(name)
        .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.to_owned()))?;
    match routine.target {
        LinkTarget::Compiled => Ok(routine_record(
            &routine.function.get_name().to_string_lossy(),
            context,
        )),
        LinkTarget::Runtime(symbol) => {
            // Aliases in different modules must share one address for the same runtime symbol.
            shared_record(&format!("CLU_v1_runtime.{symbol}"), context, |entry| {
                emit_adapter(entry, routine.function, &routine.signature, context)
            })
        }
    }
}

/// A routine with no defining object file needs one record shared across all its callers.
pub(super) fn shared_record<'ctx>(
    symbol: &str,
    context: &CodeGenContext<'ctx>,
    emit: impl FnOnce(&str) -> Result<FunctionValue<'ctx>, CodeGenError>,
) -> Result<GlobalValue<'ctx>, CodeGenError> {
    if let Some(record) = context.module.get_global(&format!("{symbol}.value")) {
        return Ok(record);
    }
    let entry = emit(&format!("{symbol}.word"))?;
    let record = routine_record(symbol, context);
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

/// The record of the routine `symbol`, which another module may define.
///
/// The address identifies the routine, so nothing may mark a record `unnamed_addr`, which would
/// let routines with identical records share one. CLU names have no dots, so the record's name
/// can't match another routine's symbol.
pub(super) fn routine_record<'ctx>(
    symbol: &str,
    context: &CodeGenContext<'ctx>,
) -> GlobalValue<'ctx> {
    let name = format!("{symbol}.value");
    context.module.get_global(&name).unwrap_or_else(|| {
        let space = Some(AddressSpace::default());
        let record = context
            .module
            .add_global(record_type(context), space, &name);
        record.set_constant(true);
        record
    })
}

/// Define the record of an ordinary routine, which needs no instance.
pub(super) fn define_record<'ctx>(
    record: GlobalValue<'ctx>,
    entry: FunctionValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) {
    let inst = context
        .context
        .ptr_type(AddressSpace::default())
        .const_null();
    record.set_initializer(&record_type(context).const_named_struct(&[
        entry.as_global_value().as_pointer_value().into(),
        inst.into(),
    ]));
}

/// Emit an entry for `function`, whose typed arguments it decodes from words.
pub(super) fn emit_adapter<'ctx>(
    name: &str,
    function: FunctionValue<'ctx>,
    signature: &Signature,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    // `function` takes the same parameters, except for the instance.
    let (is_iterator, shared): (_, &[&str]) = match signature.outputs {
        Outputs::Returns(_) => (false, &["out"]),
        Outputs::Yields(_) => (true, &["out", "body", "env"]),
    };
    let typ = entry_type(is_iterator, signature.args.len(), context);
    context.emit_nested_function(name, typ, vec![], 0, |adapter| {
        let mut params = adapter.get_param_iter();
        let mut args: Vec<BasicMetadataValueEnum> = vec![];
        for (name, param) in shared.iter().zip(params.by_ref()) {
            param.set_name(name);
            args.push(param.into());
        }
        params.next().unwrap().set_name("inst");
        for (word, typ) in params.zip(&signature.args) {
            word.set_name("word");
            args.push(decode_word(word.into_int_value(), typ, context)?.into());
        }
        let status = context
            .builder
            .build_call(function, &args, "status")?
            .try_as_basic_value()
            .basic()
            .ok_or_else(|| CodeGenError::BuildFailed("routine returned no status".to_owned()))?;
        context.builder.build_return(Some(&status))?;
        Ok(())
    })
}
