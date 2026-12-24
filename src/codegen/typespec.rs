//! Map semantic CLU type specifications to LLVM basic types.

use inkwell::{types::BasicTypeEnum, AddressSpace};

use crate::semantic::sem_tree::{self, TypeSpec};

use super::CodeGenContext;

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
            TypeSpec::String | TypeSpec::Any => {
                context.context.ptr_type(AddressSpace::default()).into()
            }
            TypeSpec::Array(..)
            | TypeSpec::Sequence(..)
            | TypeSpec::Record(..)
            | TypeSpec::Oneof(..)
            | TypeSpec::Variant(..)
            | TypeSpec::Struct(..)
            | TypeSpec::Procedure(_)
            | TypeSpec::Iterator(_)
            | TypeSpec::Date
            | TypeSpec::FileName
            | TypeSpec::Istream
            | TypeSpec::Stream => context.context.ptr_type(AddressSpace::default()).into(),
            // Every cluster value is one word, whatever its rep, so code outside a cluster never
            // depends on how the cluster represents its objects. The word is an integer rather
            // than a pointer because a rep can be a scalar such as `int` or `real`: every rep then
            // fits with one conversion, and no scalar has to pass as a pointer. A pointer rep
            // stays visible to the garbage collector, which scans words conservatively.
            TypeSpec::Cluster(_) | TypeSpec::Parameter(_) => context.context.i64_type().into(),
        };
        llvm_type
    }
}
