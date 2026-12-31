//! Simple built-in iterators, emitted into the module so that LLVM can inline them and the loop
//! body into the routine containing the `for` statement (see "Built-in iterators" in
//! cluck_internals/iterators.md).

use inkwell::IntPredicate;
use inkwell::values::{FunctionValue, IntValue, PointerValue};

use super::builtin_value::{iterator_function, iterator_signature};
use super::error::CodeGenError;
use super::module::signature_type;
use super::outcome::{load_slot, raise_if, slot, store_slot};
use super::typespec::MachineType;
use super::{CodeGenContext, Outputs};
use crate::semantic::builtins::{Implementation, ResolvedOp};
use crate::semantic::sem_tree::TypeSpec;

// Slots of `RuntimeArray` in runtime/src/array_internal.h, which sequences share.
const LOW: u32 = 0;
const SIZE: u32 = 1;
const ELEMENTS: u32 = 4;

#[derive(Clone, Copy)]
enum Items {
    Range,
    Indexes,
    Elements,
}

/// The function a `for` statement calls to run the built-in iterator `op`: one private to this
/// module for a simple iterator, and libcluck's for the others.
pub(super) fn loop_iterator<'ctx>(
    op: &ResolvedOp,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let Implementation::Iterator(symbol) = op.op().implementation else {
        return Err(CodeGenError::UnsupportedType);
    };
    let items = match symbol {
        "CLU_RT_int_from_to" => Items::Range,
        "CLU_RT_array_indexes" | "CLU_RT_sequence_indexes" => Items::Indexes,
        "CLU_RT_array_elements" | "CLU_RT_sequence_elements" => Items::Elements,
        _ => return iterator_function(op, context),
    };
    let signature = iterator_signature(op)?;
    let Outputs::Yields(yields) = &signature.outputs else {
        return Err(CodeGenError::UnsupportedType);
    };
    let [item] = yields.as_slice() else {
        return Err(CodeGenError::UnsupportedType);
    };
    let machine_type = MachineType::of(item);
    if machine_type == MachineType::Formal {
        // Only the array knows how wide its elements are.
        return iterator_function(op, context);
    }
    // Items with the same LLVM type share a function.
    let name = format!(
        "{symbol}.{}",
        machine_type
            .basic_type(context)
            .print_to_string()
            .to_string()
    );
    if let Some(function) = context.module.get_function(&name) {
        return Ok(function);
    }
    context.emit_nested_function(
        &name,
        signature_type(&signature, context),
        vec![],
        1,
        |function| emit(function, items, item, context),
    )
}

fn emit<'ctx>(
    function: FunctionValue<'ctx>,
    items: Items,
    item: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let int = context.context.i64_type();
    let status_type = context.context.i32_type();
    let builder = &context.builder;
    let param = |index, name| {
        let param = function.get_nth_param(index).unwrap();
        param.set_name(name);
        param
    };
    param(0, "out");
    let body = param(1, "body").into_pointer_value();
    let env = param(2, "env").into_pointer_value();
    let (first, last) = match items {
        Items::Range => (
            param(3, "first").into_int_value(),
            param(4, "last").into_int_value(),
        ),
        Items::Indexes | Items::Elements => {
            // Appendix II fixes the indexes at entry.
            let array = param(3, "array").into_pointer_value();
            let low = load_field(array, LOW, "low", context)?;
            let size = load_field(array, SIZE, "size", context)?;
            // The high bound is a legal int even when the array is empty.
            let end = builder.build_int_add(low, size, "end")?;
            (
                low,
                builder.build_int_sub(end, int.const_int(1, false), "high")?,
            )
        }
    };

    let entry = context.current_block()?;
    let step = context.context.append_basic_block(function, "step");
    let advance = context.context.append_basic_block(function, "advance");
    let done = context.context.append_basic_block(function, "done");
    let some = builder.build_int_compare(IntPredicate::SLE, first, last, "some")?;
    builder.build_conditional_branch(some, step, done)?;

    builder.position_at_end(step);
    let phi = builder.build_phi(int, "index")?;
    let index = phi.as_basic_value().into_int_value();
    let values = context.outcome_buffer()?;
    let value = match items {
        Items::Range | Items::Indexes => index.into(),
        Items::Elements => {
            let array = function.get_nth_param(3).unwrap().into_pointer_value();
            let address = element_address(array, index, item, context)?;
            load_slot(address, 0, item, "element", context)?
        }
    };
    store_slot(values, 0, value, item, context)?;
    let ptr = context.context.ptr_type(Default::default()).into();
    let status = builder
        .build_indirect_call(
            status_type.fn_type(&[ptr, ptr], false),
            body,
            &[env.into(), values.into()],
            "status",
        )?
        .try_as_basic_value()
        .basic()
        .ok_or_else(|| CodeGenError::BuildFailed("loop body returned no status".to_owned()))?
        .into_int_value();
    let stop = builder.build_int_compare(
        IntPredicate::EQ,
        status,
        status_type.const_int(1, false),
        "stop",
    )?;
    builder.build_conditional_branch(stop, done, advance)?;

    // Comparing before using the sum keeps a range that ends at the largest int from continuing.
    builder.position_at_end(advance);
    let next = builder.build_int_add(index, int.const_int(1, false), "next")?;
    let finished = builder.build_int_compare(IntPredicate::EQ, index, last, "finished")?;
    builder.build_conditional_branch(finished, done, step)?;
    phi.add_incoming(&[(&first, entry), (&next, advance)]);

    builder.position_at_end(done);
    builder.build_return(Some(&status_type.const_zero()))?;
    Ok(())
}

/// The address of the element at `index` now, which the loop body may have moved, or failure if
/// the body removed it.
fn element_address<'ctx>(
    array: PointerValue<'ctx>,
    index: IntValue<'ctx>,
    item: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    let low = load_field(array, LOW, "low", context)?;
    let size = load_field(array, SIZE, "size", context)?;
    let position = context.builder.build_int_sub(index, low, "position")?;
    // The high bound is a legal int, so an index below `low` wraps to at least `size`.
    let missing =
        context
            .builder
            .build_int_compare(IntPredicate::UGE, position, size, "missing")?;
    raise_if(context, missing, "bounds", "bounds")?;
    let elements = context
        .builder
        .build_load(
            context.context.ptr_type(Default::default()),
            slot(array, ELEMENTS, context)?,
            "elements",
        )?
        .into_pointer_value();
    let width = match MachineType::of(item) {
        MachineType::Bit | MachineType::Byte => context.context.i8_type(),
        _ => context.context.i64_type(),
    };
    // SAFETY: `position` is less than the array's size.
    Ok(unsafe {
        context
            .builder
            .build_in_bounds_gep(width, elements, &[position], "address")?
    })
}

fn load_field<'ctx>(
    array: PointerValue<'ctx>,
    field: u32,
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    Ok(context
        .builder
        .build_load(
            context.context.i64_type(),
            slot(array, field, context)?,
            name,
        )?
        .into_int_value())
}
