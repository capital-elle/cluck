use inkwell::{
    types::{BasicMetadataTypeEnum, BasicTypeEnum},
    AddressSpace,
};

use crate::semantic::sem_tree::{self, TypeSpec};

use super::CodeGenContext;

pub trait LLVMTypes {
    fn to_llvm_md_type<'ctx>(&self, context: &CodeGenContext<'ctx>) -> BasicMetadataTypeEnum<'ctx>;
    fn to_basic_type<'ctx>(&self, context: &CodeGenContext<'ctx>) -> BasicTypeEnum<'ctx>;
}

impl LLVMTypes for sem_tree::TypeSpec {
    fn to_llvm_md_type<'ctx>(&self, context: &CodeGenContext<'ctx>) -> BasicMetadataTypeEnum<'ctx> {
        self.to_basic_type(context).into()
    }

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
            TypeSpec::Array(..) => context.context.ptr_type(AddressSpace::default()).into(),
        };
        llvm_type
    }
}
