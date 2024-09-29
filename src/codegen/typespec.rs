use inkwell::types::BasicMetadataTypeEnum;

use crate::parser::ast::{self, TypeSpec};

use super::CodeGenContext;

pub fn to_llvm_md_type<'ctx>(
    typ: &ast::TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> BasicMetadataTypeEnum<'ctx> {
    let llvm_type: BasicMetadataTypeEnum = match typ {
        TypeSpec::Int => context.context.i64_type().into(),
        TypeSpec::Bool => context.context.bool_type().into(),
        // In CLU null, is a type with one possible value, so we can represent it as a bool
        // whose value we ignore.
        TypeSpec::Null => context.context.bool_type().into(),
    };
    llvm_type
}
