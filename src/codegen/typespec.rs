//! Map semantic CLU type specifications to LLVM basic types.

use inkwell::{AddressSpace, types::BasicTypeEnum};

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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use inkwell::context::Context;

    use super::*;
    use crate::semantic::instance::ClusterType;
    use crate::semantic::sem_tree::{Field, Fields, FormalId, RoutineType};
    use crate::testing::utils::snapshot_codegen_context;

    #[test]
    fn every_type_has_the_llvm_type_that_holds_its_values() {
        let llvm_ctx = Context::create();
        let context = snapshot_codegen_context(&llvm_ctx, "types");
        let fields = || {
            Arc::new(
                Fields::new(vec![Field {
                    name: "x".to_owned(),
                    typ: TypeSpec::Int,
                }])
                .unwrap(),
            )
        };
        let routine = || {
            Arc::new(RoutineType {
                args: vec![],
                results: vec![],
                signals: vec![],
            })
        };
        let bit: BasicTypeEnum = llvm_ctx.bool_type().into();
        let byte: BasicTypeEnum = llvm_ctx.i8_type().into();
        let word: BasicTypeEnum = llvm_ctx.i64_type().into();
        let real: BasicTypeEnum = llvm_ctx.f64_type().into();
        let ptr: BasicTypeEnum = llvm_ctx.ptr_type(AddressSpace::default()).into();

        let types = [
            (TypeSpec::Null, bit),
            (TypeSpec::Bool, bit),
            (TypeSpec::Char, byte),
            (TypeSpec::Int, word),
            (TypeSpec::Real, real),
            (TypeSpec::String, ptr),
            (TypeSpec::Any, ptr),
            (TypeSpec::Date, ptr),
            (TypeSpec::FileName, ptr),
            (TypeSpec::Istream, ptr),
            (TypeSpec::Stream, ptr),
            (TypeSpec::Array(Arc::new(TypeSpec::Int)), ptr),
            (TypeSpec::Sequence(Arc::new(TypeSpec::Int)), ptr),
            (TypeSpec::Record(fields()), ptr),
            (TypeSpec::Struct(fields()), ptr),
            (TypeSpec::Oneof(fields()), ptr),
            (TypeSpec::Variant(fields()), ptr),
            (TypeSpec::Procedure(routine()), ptr),
            (TypeSpec::Iterator(routine()), ptr),
            (
                TypeSpec::Cluster(Arc::new(ClusterType::from("point".to_owned()))),
                word,
            ),
            (
                TypeSpec::Parameter(Arc::new(FormalId {
                    owner: "set".to_owned(),
                    name: "t".to_owned(),
                })),
                word,
            ),
        ];
        for (typ, expected) in types {
            assert_eq!(typ.to_basic_type(&context), expected, "LLVM type of {typ}");
        }
    }
}
