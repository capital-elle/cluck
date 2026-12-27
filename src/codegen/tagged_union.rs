//! Slot 0 holds the canonical tag index. Slot 1 holds the active value encoded as a full word,
//! so changing a pointer to a byte also clears the rest of the old pointer.

use inkwell::IntPredicate;
use inkwell::values::{
    AnyValue, AnyValueEnum, BasicValueEnum, FunctionValue, IntValue, PointerValue,
};

use super::CodeGenContext;
use super::builtin::{decode_word, emit_builtin, encode_word};
use super::error::CodeGenError;
use super::outcome::{load_slot, raise_if, store_slot};
use super::record::allocate;
use super::record_ops::{pointer_arg, return_helper_value};
use crate::semantic::builtins::{HelperOp, ResolvedOp, UnionOp, lookup};
use crate::semantic::sem_tree::{Fields, TypeSpec};

fn word<'ctx>(
    object: PointerValue<'ctx>,
    slot: u32,
    context: &CodeGenContext<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    Ok(load_slot(
        object,
        slot,
        &TypeSpec::Int,
        if slot == 0 { "tag" } else { "payload" },
        context,
    )?
    .into_int_value())
}

/// Load the canonical tag index of a oneof or variant object.
pub(super) fn load_tag<'ctx>(
    object: PointerValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<IntValue<'ctx>, CodeGenError> {
    word(object, 0, context)
}

/// Load the value component of a oneof or variant object whose tag has type `typ`.
pub(super) fn load_value<'ctx>(
    object: PointerValue<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
    decode_word(word(object, 1, context)?, typ, context)
}

fn write_pair<'ctx>(
    object: PointerValue<'ctx>,
    tag: IntValue<'ctx>,
    payload: IntValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    store_slot(object, 0, tag.into(), &TypeSpec::Int, context)?;
    store_slot(object, 1, payload.into(), &TypeSpec::Int, context)
}

fn copy_pair<'ctx>(
    dest: PointerValue<'ctx>,
    src: PointerValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    write_pair(
        dest,
        word(src, 0, context)?,
        word(src, 1, context)?,
        context,
    )
}

pub(super) fn emit<'ctx>(
    op: &ResolvedOp,
    kind: UnionOp,
    args: &[AnyValueEnum<'ctx>],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let void = context.context.i32_type().const_zero().as_any_value_enum();
    let selected_tag = || -> Result<IntValue<'ctx>, CodeGenError> {
        let index = op
            .selector()
            .ok_or_else(|| CodeGenError::BuildFailed(format!("{op} needs a tag")))?;
        Ok(context.context.i64_type().const_int(index as u64, false))
    };
    match kind {
        UnionOp::Assign => {
            let dest = pointer_arg(op, args[0])?;
            let src = pointer_arg(op, args[1])?;
            copy_pair(dest, src, context)?;
            Ok(void)
        }
        UnionOp::Make => {
            let tag = selected_tag()?;
            let payload = encode_word(args[0], &op.args()[0], context)?.into_int_value();
            let object = allocate(op.owner(), context)?;
            write_pair(object, tag, payload, context)?;
            Ok(object.as_any_value_enum())
        }
        UnionOp::Change => {
            let tag = selected_tag()?;
            let payload = encode_word(args[1], &op.args()[1], context)?.into_int_value();
            write_pair(pointer_arg(op, args[0])?, tag, payload, context)?;
            Ok(void)
        }
        UnionOp::Is | UnionOp::Value => {
            let tag = selected_tag()?;
            let object = pointer_arg(op, args[0])?;
            let actual = word(object, 0, context)?;
            let matches =
                context
                    .builder
                    .build_int_compare(IntPredicate::EQ, actual, tag, "matches")?;
            if kind == UnionOp::Is {
                return Ok(matches.as_any_value_enum());
            }
            raise_if(
                context,
                context.builder.build_not(matches, "mismatch")?,
                "wrong_tag",
                "wrong_tag",
            )?;
            Ok(
                decode_word(word(object, 1, context)?, &op.returns()[0], context)?
                    .as_any_value_enum(),
            )
        }
    }
}

pub(super) fn emit_helper<'ctx>(
    op: &ResolvedOp,
    helper: HelperOp,
    tags: &Fields,
    params: &[BasicValueEnum<'ctx>],
    result_type: &TypeSpec,
    function: FunctionValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let (left, right, name) = match (helper, params) {
        (HelperOp::Compare(name), &[left, right]) => (left, Some(right), name),
        (HelperOp::ShallowCopy, &[object]) => {
            let src = pointer_arg(op, object.into())?;
            let dest = allocate(result_type, context)?;
            copy_pair(dest, src, context)?;
            return return_helper_value(dest.into(), result_type, context);
        }
        (HelperOp::Copy, &[object]) => (object, None, "copy"),
        _ => {
            return Err(CodeGenError::BuildFailed(format!(
                "invalid union helper for {op}"
            )));
        }
    };
    let left = pointer_arg(op, left.into())?;
    let tag = word(left, 0, context)?;
    let invalid = context.context.append_basic_block(function, "invalid_tag");
    let right = if let Some(right) = right {
        let right = pointer_arg(op, right.into())?;
        let same = context.builder.build_int_compare(
            IntPredicate::EQ,
            tag,
            word(right, 0, context)?,
            "same_tag",
        )?;
        let compare = context.context.append_basic_block(function, "compare");
        let different = context.context.append_basic_block(function, "different");
        context
            .builder
            .build_conditional_branch(same, compare, different)?;
        context.builder.position_at_end(different);
        return_helper_value(
            context.context.bool_type().const_zero().into(),
            &TypeSpec::Bool,
            context,
        )?;
        context.builder.position_at_end(compare);
        Some(right)
    } else {
        None
    };

    let cases: Vec<_> = tags
        .iter()
        .enumerate()
        .map(|(i, field)| {
            (
                context.context.i64_type().const_int(i as u64, false),
                context.context.append_basic_block(function, &field.name),
            )
        })
        .collect();
    context.builder.build_switch(tag, invalid, &cases)?;
    context.builder.position_at_end(invalid);
    context.builder.build_unreachable()?;
    for (field, (_, block)) in tags.iter().zip(cases) {
        context.builder.position_at_end(block);
        let typ = &field.typ;
        let component = lookup(typ, name)
            .ok_or_else(|| CodeGenError::BuildFailed(format!("{typ} lacks {name}")))?;
        let a = decode_word(word(left, 1, context)?, typ, context)?;
        let result = if let Some(right) = right {
            let b = decode_word(word(right, 1, context)?, typ, context)?;
            emit_builtin(&component, &[a.into(), b.into()], context)?
                .into_int_value()
                .into()
        } else {
            let copied = emit_builtin(&component, &[a.into()], context)?;
            let payload = encode_word(copied, typ, context)?.into_int_value();
            let object = allocate(result_type, context)?;
            write_pair(object, tag, payload, context)?;
            object.into()
        };
        return_helper_value(result, result_type, context)?;
    }
    Ok(())
}
