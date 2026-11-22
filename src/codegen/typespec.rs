//! Map semantic CLU type specifications to LLVM basic types.

use inkwell::{types::BasicTypeEnum, AddressSpace};

use crate::semantic::sem_tree::{self, TypeSpec};

use super::CodeGenContext;

/// The LLVM return type for a routine's results. A routine without results returns an unused i64,
/// and one with several results returns them together as a struct.
pub fn return_type<'ctx>(
    returns: &[TypeSpec],
    context: &CodeGenContext<'ctx>,
) -> BasicTypeEnum<'ctx> {
    match returns {
        [] => context.context.i64_type().into(),
        [result] => result.to_basic_type(context),
        results => {
            let fields: Vec<_> = results.iter().map(|r| r.to_basic_type(context)).collect();
            context.context.struct_type(&fields, false).into()
        }
    }
}

pub trait LLVMTypes {
    fn to_basic_type<'ctx>(&self, context: &CodeGenContext<'ctx>) -> BasicTypeEnum<'ctx>;
}

impl LLVMTypes for sem_tree::TypeSpec {
    fn to_basic_type<'ctx>(&self, context: &CodeGenContext<'ctx>) -> BasicTypeEnum<'ctx> {
        let llvm_type: BasicTypeEnum = match self {
            TypeSpec::Int => context.context.i64_type().into(),
            TypeSpec::Bool => context.context.bool_type().into(),
            // In CLU null, is a type with one possible value, so we can represent it as a bool
            // whose value we ignore.
            TypeSpec::Null => context.context.bool_type().into(),
            TypeSpec::Real => context.context.f64_type().into(),
            TypeSpec::Char => context.context.i8_type().into(),
            TypeSpec::String => context.context.ptr_type(AddressSpace::default()).into(),
            TypeSpec::Array(..) | TypeSpec::Stream => {
                context.context.ptr_type(AddressSpace::default()).into()
            }
        };
        llvm_type
    }
}
