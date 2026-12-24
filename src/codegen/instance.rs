//! The definition, actual and instance layouts are shared with runtime/src/instance.h.

use super::expression::codegen_string_literal;
use super::outcome::{call_routine, routine_type, slot};
use super::{Assignment, CodeGenContext, CodeGenError, Symbol};
use crate::lex::CluString;
use crate::semantic::builtins::ResolvedOp;
use crate::semantic::instance::{Actual, ClusterType, Instance, Node};
use crate::semantic::requirements::{Operations, Source};
use crate::semantic::sem_tree::{FormalId, OwnVar, Parameter, TypeSpec};
use inkwell::module::Linkage;
use inkwell::types::StructType;
use inkwell::values::{BasicMetadataValueEnum, FunctionValue, GlobalValue, IntValue, PointerValue};
use inkwell::AddressSpace;

type Result<T> = std::result::Result<T, CodeGenError>;

fn definition<'c>(symbol: &str, c: &CodeGenContext<'c>) -> GlobalValue<'c> {
    c.module.get_global(symbol).unwrap_or_else(|| {
        let ptr = c.context.ptr_type(AddressSpace::default());
        let ty = c
            .context
            .struct_type(&[ptr.into(), c.context.i64_type().into()], false);
        c.module
            .add_global(ty, Some(AddressSpace::default()), symbol)
    })
}

pub(super) fn define_cluster<'c>(
    name: &str,
    parameters: &[Parameter],
    own: &[OwnVar],
    c: &CodeGenContext<'c>,
) -> Result<()> {
    let kinds = parameters.iter().map(|param| match param {
        Parameter::Type(_) => Ok(0),
        Parameter::Constant(_, typ) => constant_kind(typ),
    });
    define(&cluster_symbol(name, kinds)?, None, own, c);
    Ok(())
}

pub(super) fn define_routine<'c>(
    entry: FunctionValue<'c>,
    own: &[OwnVar],
    c: &CodeGenContext<'c>,
) -> GlobalValue<'c> {
    let symbol = format!("{}.definition", entry.get_name().to_string_lossy());
    define(&symbol, Some(entry), own, c)
}

fn define<'c>(
    symbol: &str,
    entry: Option<FunctionValue<'c>>,
    own: &[OwnVar],
    c: &CodeGenContext<'c>,
) -> GlobalValue<'c> {
    let ptr = c.context.ptr_type(AddressSpace::default());
    let entry = entry.map_or(ptr.const_null(), |f| f.as_global_value().as_pointer_value());
    // Each variable gets a word and a separate assignment bit in the next word.
    let bytes = own.iter().map(|o| o.vars.len() as u64 * 16).sum();
    let value = c.context.const_struct(
        &[
            entry.into(),
            c.context.i64_type().const_int(bytes, false).into(),
        ],
        false,
    );
    let global = definition(symbol, c);
    global.set_constant(true);
    global.set_initializer(&value);
    global
}

fn layout<'c>(c: &CodeGenContext<'c>) -> StructType<'c> {
    let ptr = c.context.ptr_type(AddressSpace::default());
    let byte = c.context.i8_type();
    let descriptor = byte.array_type(2);
    let record = ptr.array_type(2);
    c.context.struct_type(
        &[
            ptr.into(),
            ptr.into(),
            ptr.into(),
            ptr.into(),
            ptr.into(),
            byte.into(),
            descriptor.into(),
            record.into(),
        ],
        false,
    )
}

fn field<'c>(
    inst: PointerValue<'c>,
    index: u32,
    label: &str,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    Ok(c.builder.build_struct_gep(layout(c), inst, index, label)?)
}

fn read_ptr<'c>(
    address: PointerValue<'c>,
    name: &str,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    Ok(c.builder
        .build_load(c.context.ptr_type(AddressSpace::default()), address, name)?
        .into_pointer_value())
}

pub(super) fn bind<'c>(
    inst: PointerValue<'c>,
    name: &str,
    parameters: &[Parameter],
    cluster: Option<&crate::semantic::sem_tree::Cluster>,
    own: &[OwnVar],
    c: &CodeGenContext<'c>,
) -> Result<()> {
    let split = parameters.partition_point(|p| p.id().owner != name);
    if split > 0 {
        let cluster = cluster.ok_or(CodeGenError::UnsupportedType)?;
        let parent = read_ptr(field(inst, 1, "enclosing.addr", c)?, "enclosing", c)?;
        bind_instance(
            parent,
            &cluster.name,
            &parameters[..split],
            &cluster.own_vars,
            c,
        )?;
    }
    bind_instance(inst, name, &parameters[split..], own, c)
}

fn bind_instance<'c>(
    inst: PointerValue<'c>,
    owner: &str,
    parameters: &[Parameter],
    own: &[OwnVar],
    c: &CodeGenContext<'c>,
) -> Result<()> {
    if !parameters.is_empty() {
        let args = read_ptr(field(inst, 2, "actuals.addr", c)?, "actuals", c)?;
        for (i, p) in (0u32..).zip(parameters) {
            let typ = match p {
                Parameter::Type(id) => TypeSpec::Parameter(id.clone()),
                Parameter::Constant(_, t) => t.clone(),
            };
            c.add_symbol(&p.id().name, slot(args, 2 * i + 1, c)?, &typ)?;
        }
    }
    if own.is_empty() {
        return Ok(());
    }
    let ptr = c.context.ptr_type(AddressSpace::default());
    let alloc = c.runtime_function("CLU_RT_instance_block", routine_type(&[ptr.into()], c))?;
    let out = call_routine(alloc, &[inst.into()], &[], c)?;
    let block = read_ptr(out, "own.block", c)?;
    for (i, (name, typ)) in (0u32..).zip(own.iter().flat_map(|o| &o.vars)) {
        c.bind_symbol(
            name,
            Symbol {
                ptr: slot(block, 2 * i, c)?,
                typ: typ.clone(),
                assignment: Assignment::Tracked(slot(block, 2 * i + 1, c)?),
            },
        )?;
    }
    c.add_symbol(
        &format!("{owner}.started"),
        field(inst, 5, "started", c)?,
        &TypeSpec::Bool,
    )
}

pub(super) fn word<'c>(id: &FormalId, c: &CodeGenContext<'c>) -> Result<IntValue<'c>> {
    let address = c.variable(&id.name)?.ptr;
    Ok(c.builder
        .build_load(c.context.i64_type(), address, "actual")?
        .into_int_value())
}

pub(super) fn width<'c>(id: &FormalId, c: &CodeGenContext<'c>) -> Result<IntValue<'c>> {
    let ptr = c.context.ptr_type(AddressSpace::default());
    let desc = c
        .builder
        .build_int_to_ptr(word(id, c)?, ptr, "descriptor")?;
    let width = c.builder.build_load(c.context.i8_type(), desc, "width")?;
    Ok(c.builder
        .build_int_z_extend(width.into_int_value(), c.context.i64_type(), "size")?)
}

pub(super) fn bind_operations<'c>(inst: PointerValue<'c>, c: &CodeGenContext<'c>) -> Result<()> {
    c.add_symbol(
        ".operations",
        field(inst, 3, "operations.addr", c)?,
        &TypeSpec::Int,
    )
}

pub(super) fn required<'c>(index: usize, c: &CodeGenContext<'c>) -> Result<PointerValue<'c>> {
    let table = read_ptr(c.variable(".operations")?.ptr, "operations", c)?;
    let index = u32::try_from(index).map_err(|_| CodeGenError::UnsupportedType)?;
    read_ptr(slot(table, index, c)?, "operation", c)
}

pub(super) fn record<'c>(i: &Instance, c: &CodeGenContext<'c>) -> Result<PointerValue<'c>> {
    let mut descriptors = Descriptors::new();
    let slots = operations(&i.operations, &mut descriptors, c)?;
    generic(i, &slots, &mut descriptors, c)
}

pub(super) fn builtin_record<'c>(
    op: &ResolvedOp,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    let mut descriptors = Descriptors::new();
    let slots = match &op.operations {
        Some(table) => operations(table, &mut descriptors, c)?,
        None => vec![],
    };
    builtin(op, &slots, &mut descriptors, c)
}

// Emit each record once, after the records it needs. Siblings can share
// children, so reversing the order of discovery isn't sufficient.
fn operations<'c>(
    table: &Operations,
    descriptors: &mut Descriptors<'c>,
    c: &CodeGenContext<'c>,
) -> Result<Vec<PointerValue<'c>>> {
    let mut values = vec![None; table.records.len()];
    let mut pending: Vec<_> = table.slots.iter().map(|&i| (i, false)).collect();
    while let Some((i, expanded)) = pending.pop() {
        if values[i].is_some() {
            continue;
        }
        let record = &table.records[i];
        if !expanded && !record.slots.is_empty() {
            pending.push((i, true));
            pending.extend(record.slots.iter().map(|&j| (j, false)));
            continue;
        }
        let slots: Vec<_> = record.slots.iter().map(|&j| values[j].unwrap()).collect();
        values[i] = Some(match &record.source {
            Source::Forward(slot) => required(*slot, c)?,
            Source::Compiled {
                name,
                iterator,
                fingerprint,
            } => {
                let symbol = super::module::routine_symbol(name, *iterator, *fingerprint);
                super::routine_value::routine_record(&symbol, c).as_pointer_value()
            }
            Source::Generic(instance) => generic(instance, &slots, descriptors, c)?,
            Source::Builtin(op) => builtin(op, &slots, descriptors, c)?,
        });
    }
    Ok(table.slots.iter().map(|&i| values[i].unwrap()).collect())
}

fn generic<'c>(
    i: &Instance,
    slots: &[PointerValue<'c>],
    descriptors: &mut Descriptors<'c>,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    let parent = i
        .enclosing
        .as_deref()
        .map(|cluster| cluster_instance(cluster, descriptors, c))
        .transpose()?;
    let symbol = format!(
        "CLU_v1_generic_{}${:016x}.definition",
        i.name, i.fingerprint
    );
    let inst = find(&symbol, parent, &i.actuals, slots, descriptors, c)?;
    field(inst, 7, "routine", c)
}

fn builtin<'c>(
    op: &ResolvedOp,
    slots: &[PointerValue<'c>],
    descriptors: &mut Descriptors<'c>,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    if op.owner().shared_node().is_none() {
        return Ok(super::builtin_value::primitive_record(op, c)?.as_pointer_value());
    }
    use crate::semantic::builtins::Implementation;
    let missing = match op.op().implementation {
        Implementation::Collection { .. } => {
            let count = op.owner().fields().map_or(1, |f| f.as_slice().len());
            slots.len() != count
        }
        Implementation::Helper(helper) if helper.component_op().is_some() => op
            .owner()
            .fields()
            .is_none_or(|f| f.as_slice().len() != slots.len()),
        _ => false,
    };
    if missing {
        return Err(CodeGenError::BuildFailed(format!(
            "missing component operations for {op}"
        )));
    }
    let owner = constructed(op.owner(), descriptors, c)?;
    let symbol = format!("CLU_v1_builtin_{}.definition", op.op());
    if c.module.get_global(&symbol).is_none() {
        let entry = super::builtin_value::shared_entry(op, &format!("{}.word", symbol), c)?;
        define(&symbol, Some(entry), &[], c).set_linkage(Linkage::LinkOnceODR);
    }
    let args = match op.owner() {
        TypeSpec::Array(t) | TypeSpec::Sequence(t) => vec![Actual::Type(t.as_ref().clone())],
        _ => op
            .selector()
            .map(|i| Actual::Int(i as i64))
            .into_iter()
            .collect(),
    };
    let inst = find(&symbol, Some(owner), &args, slots, descriptors, c)?;
    field(inst, 7, "routine", c)
}

/// The descriptor of `typ`, whose address identifies the type at run time.
pub(super) fn type_descriptor<'c>(
    typ: &TypeSpec,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    descriptor(typ, &mut Descriptors::new(), c)
}

/// The record of `force[target]`.
pub(super) fn force_record<'c>(
    target: &TypeSpec,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    let inst = find(
        "CLU_RT_definition_force",
        None,
        &[Actual::Type(target.clone())],
        &[],
        &mut Descriptors::new(),
        c,
    )?;
    field(inst, 7, "routine", c)
}

type Descriptors<'c> = std::collections::HashMap<Node, PointerValue<'c>>;

// The cluster descriptor depends only on the ordered parameter kinds. Each
// operation's own symbol checks its public signature separately.
fn cluster_symbol(name: &str, kinds: impl Iterator<Item = Result<u64>>) -> Result<String> {
    let mut symbol = format!("CLU_v1_cluster_{name}");
    for kind in kinds {
        symbol.push('$');
        symbol.push_str(&kind?.to_string());
    }
    Ok(symbol)
}

fn cluster_instance<'c>(
    cluster: &ClusterType,
    descriptors: &mut Descriptors<'c>,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    let kinds = cluster.actuals.iter().map(|arg| actual_kind(arg, c));
    find(
        &cluster_symbol(&cluster.name, kinds)?,
        None,
        &cluster.actuals,
        &[],
        descriptors,
        c,
    )
}

fn find<'c>(
    symbol: &str,
    parent: Option<PointerValue<'c>>,
    args: &[Actual],
    operations: &[PointerValue<'c>],
    descriptors: &mut Descriptors<'c>,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    let ptr = c.context.ptr_type(AddressSpace::default());
    let int = c.context.i64_type();
    let count = u32::try_from(args.len()).map_err(|_| CodeGenError::UnsupportedType)?;
    let data = if args.is_empty() {
        ptr.const_null()
    } else {
        c.build_entry_alloca(int.array_type(2 * count).into(), "actuals")?
    };
    for (i, arg) in (0u32..).zip(args) {
        let kind = actual_kind(arg, c)?;
        let value = encode(arg, descriptors, c)?;
        c.builder
            .build_store(slot(data, 2 * i, c)?, int.const_int(kind, false))?;
        c.builder.build_store(slot(data, 2 * i + 1, c)?, value)?;
    }
    let length = u32::try_from(operations.len()).map_err(|_| CodeGenError::UnsupportedType)?;
    let table = if length == 0 {
        ptr.const_null()
    } else {
        let table = c.build_entry_alloca(ptr.array_type(length).into(), "operations")?;
        for (i, op) in (0u32..).zip(operations) {
            c.builder.build_store(slot(table, i, c)?, *op)?;
        }
        table
    };
    let p = ptr.into();
    let function = c.runtime_function(
        "CLU_RT_find_instance",
        routine_type(&[p, p, p, int.into(), p, int.into()], c),
    )?;
    let params: [BasicMetadataValueEnum; 6] = [
        definition(symbol, c).as_pointer_value().into(),
        parent.unwrap_or(ptr.const_null()).into(),
        data.into(),
        int.const_int(count.into(), false).into(),
        table.into(),
        int.const_int(length.into(), false).into(),
    ];
    let out = call_routine(function, &params, &[], c)?;
    read_ptr(out, "instance", c)
}

fn constant_kind(typ: &TypeSpec) -> Result<u64> {
    Ok(match typ {
        TypeSpec::Int => 1,
        TypeSpec::Real => 2,
        TypeSpec::Bool => 3,
        TypeSpec::Char => 4,
        TypeSpec::String => 5,
        TypeSpec::Null => 6,
        _ => return Err(CodeGenError::UnsupportedType),
    })
}

fn actual_kind(arg: &Actual, c: &CodeGenContext<'_>) -> Result<u64> {
    match arg {
        Actual::Type(_) => Ok(0),
        Actual::Int(_) => constant_kind(&TypeSpec::Int),
        Actual::Real(_) => constant_kind(&TypeSpec::Real),
        Actual::Bool(_) => constant_kind(&TypeSpec::Bool),
        Actual::Char(_) => constant_kind(&TypeSpec::Char),
        Actual::String(_) => constant_kind(&TypeSpec::String),
        Actual::Null => constant_kind(&TypeSpec::Null),
        Actual::Parameter(id) => constant_kind(&c.symbol_type(&id.name)?),
    }
}

fn encode<'c>(
    arg: &Actual,
    descriptors: &mut Descriptors<'c>,
    c: &CodeGenContext<'c>,
) -> Result<IntValue<'c>> {
    let int = c.context.i64_type();
    let bits = |n| int.const_int(n, false);
    Ok(match arg {
        Actual::Type(t) => {
            let key = t.shared_node();
            let ptr = if let Some(ptr) = key.and_then(|k| descriptors.get(&k)) {
                *ptr
            } else {
                let ptr = descriptor(t, descriptors, c)?;
                if let Some(key) = key {
                    descriptors.insert(key, ptr);
                }
                ptr
            };
            c.builder.build_ptr_to_int(ptr, int, "type.word")?
        }
        Actual::Int(n) => bits(*n as u64),
        Actual::Real(r) => bits(*r),
        Actual::Bool(b) => bits((*b).into()),
        Actual::Char(ch) => bits(ch.0.into()),
        Actual::String(s) => c.builder.build_ptr_to_int(
            codegen_string_literal(&s.0, c).into_pointer_value(),
            int,
            "string.word",
        )?,
        Actual::Null => bits(0),
        Actual::Parameter(id) => word(id, c)?,
    })
}

fn descriptor<'c>(
    typ: &TypeSpec,
    descriptors: &mut Descriptors<'c>,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    let byte = c.context.i8_type();
    let desc = |name: &str| {
        c.module.get_global(name).unwrap_or_else(|| {
            c.module
                .add_global(byte.array_type(2), Some(AddressSpace::default()), name)
        })
    };
    match typ {
        TypeSpec::Parameter(id) => Ok(c.builder.build_int_to_ptr(
            word(id, c)?,
            c.context.ptr_type(AddressSpace::default()),
            "type",
        )?),
        TypeSpec::Cluster(cluster) if cluster.actuals.is_empty() => {
            let g = desc(&format!("CLU_v1_type_{}", cluster.name));
            g.set_linkage(Linkage::LinkOnceODR);
            g.set_constant(true);
            g.set_initializer(
                &byte.const_array(&[byte.const_int(8, false), byte.const_int(1, false)]),
            );
            Ok(g.as_pointer_value())
        }
        TypeSpec::Cluster(cluster) => {
            field(cluster_instance(cluster, descriptors, c)?, 6, "type", c)
        }
        t if t.shared_node().is_some() => field(constructed(t, descriptors, c)?, 6, "type", c),
        _ => Ok(desc(&format!(
            "CLU_RT_type_{}",
            typ.to_string().to_ascii_lowercase()
        ))
        .as_pointer_value()),
    }
}

fn constructed<'c>(
    typ: &TypeSpec,
    descriptors: &mut Descriptors<'c>,
    c: &CodeGenContext<'c>,
) -> Result<PointerValue<'c>> {
    let name = |s: &str| Actual::String(CluString::from(s.as_bytes()));
    let mut args = vec![];
    let family = match typ {
        TypeSpec::Array(t) | TypeSpec::Sequence(t) => {
            args.push(Actual::Type(t.as_ref().clone()));
            if matches!(typ, TypeSpec::Array(_)) {
                "array"
            } else {
                "sequence"
            }
        }
        TypeSpec::Record(fields)
        | TypeSpec::Struct(fields)
        | TypeSpec::Oneof(fields)
        | TypeSpec::Variant(fields) => {
            for field in fields.iter() {
                args.extend([name(&field.name), Actual::Type(field.typ.clone())]);
            }
            match typ {
                TypeSpec::Record(_) => "record",
                TypeSpec::Struct(_) => "struct",
                TypeSpec::Oneof(_) => "oneof",
                _ => "variant",
            }
        }
        TypeSpec::Procedure(r) | TypeSpec::Iterator(r) => {
            for list in [&r.args, &r.results] {
                args.push(Actual::Int(list.len() as i64));
                args.extend(list.iter().cloned().map(Actual::Type));
            }
            for signal in &r.signals {
                args.push(name(&signal.name));
                args.extend(signal.types.iter().cloned().map(Actual::Type));
            }
            if matches!(typ, TypeSpec::Procedure(_)) {
                "proctype"
            } else {
                "itertype"
            }
        }
        _ => return Err(CodeGenError::UnsupportedType),
    };
    find(
        &format!("CLU_RT_definition_{family}"),
        None,
        &args,
        &[],
        descriptors,
        c,
    )
}

// Only the first byte of a narrow slot is defined. Reading the whole word and
// masking afterwards could use uninitialized memory.
pub(super) fn access<'c>(
    address: PointerValue<'c>,
    id: &FormalId,
    store: Option<IntValue<'c>>,
    c: &CodeGenContext<'c>,
) -> Result<IntValue<'c>> {
    let b = &c.builder;
    let word = c.context.i64_type();
    let byte = c.context.i8_type();
    let f = c.current_function()?;
    let narrow = c.context.append_basic_block(f, "slot.byte");
    let wide = c.context.append_basic_block(f, "slot.word");
    let done = c.context.append_basic_block(f, "slot.done");
    let small = b.build_int_compare(
        inkwell::IntPredicate::EQ,
        width(id, c)?,
        word.const_int(1, false),
        "narrow",
    )?;
    b.build_conditional_branch(small, narrow, wide)?;
    b.position_at_end(narrow);
    if let Some(value) = store {
        b.build_store(address, b.build_int_truncate(value, byte, "byte")?)?;
        b.build_unconditional_branch(done)?;
        b.position_at_end(wide);
        b.build_store(address, value)?;
        b.build_unconditional_branch(done)?;
        b.position_at_end(done);
        return Ok(value);
    }
    let first = b.build_load(byte, address, "byte")?.into_int_value();
    let small = b.build_int_z_extend(first, word, "extended")?;
    b.build_unconditional_branch(done)?;
    b.position_at_end(wide);
    let full = b.build_load(word, address, "word")?;
    b.build_unconditional_branch(done)?;
    b.position_at_end(done);
    let result = b.build_phi(word, "value")?;
    result.add_incoming(&[(&small, narrow), (&full, wide)]);
    Ok(result.as_basic_value().into_int_value())
}
