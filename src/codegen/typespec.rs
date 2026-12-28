//! Classify semantic CLU types by how their values are held in machine words, and map them to
//! LLVM basic types.

use inkwell::{AddressSpace, types::BasicTypeEnum};

use crate::semantic::sem_tree::{self, TypeSpec};

use super::CodeGenContext;

/// How generated code holds a value of a CLU type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MachineType {
    /// An `i1`.
    Bit,
    /// An `i8`.
    Byte,
    /// An `i64` that never holds a pointer.
    Int,
    /// An `f64`.
    Real,
    /// An LLVM `ptr`.
    Pointer,
    /// An `i64` holding a cluster value. Every cluster value is one word, whatever its rep, so code
    /// outside a cluster never depends on how the cluster represents its objects. The word is an
    /// integer rather than a pointer because a rep can be a scalar such as `int` or `real`: every
    /// rep then fits with one conversion, and no scalar has to pass as a pointer. A pointer rep
    /// stays visible to the garbage collector, which scans words conservatively.
    Word,
    /// An `i64` holding a value of a type parameter. It is a word like a cluster value, but its
    /// width in a collection is only known at run time.
    Formal,
}

impl MachineType {
    pub(super) fn of(typ: &TypeSpec) -> Self {
        match typ {
            // In CLU null is a type with one possible value, so it is a bit whose value is ignored.
            TypeSpec::Null | TypeSpec::Bool => Self::Bit,
            TypeSpec::Char => Self::Byte,
            TypeSpec::Int => Self::Int,
            TypeSpec::Real => Self::Real,
            TypeSpec::String
            | TypeSpec::Any
            | TypeSpec::Array(_)
            | TypeSpec::Sequence(_)
            | TypeSpec::Record(_)
            | TypeSpec::Oneof(_)
            | TypeSpec::Variant(_)
            | TypeSpec::Struct(_)
            | TypeSpec::Procedure(_)
            | TypeSpec::Iterator(_)
            | TypeSpec::Date
            | TypeSpec::FileName
            | TypeSpec::Istream
            | TypeSpec::Stream => Self::Pointer,
            TypeSpec::Cluster(_) => Self::Word,
            TypeSpec::Parameter(_) => Self::Formal,
        }
    }

    pub(super) fn basic_type<'ctx>(self, context: &CodeGenContext<'ctx>) -> BasicTypeEnum<'ctx> {
        let llvm = context.context;
        match self {
            Self::Bit => llvm.bool_type().into(),
            Self::Byte => llvm.i8_type().into(),
            Self::Int | Self::Word | Self::Formal => llvm.i64_type().into(),
            Self::Real => llvm.f64_type().into(),
            Self::Pointer => llvm.ptr_type(AddressSpace::default()).into(),
        }
    }

    /// Whether a value of this type can keep a GC object alive, so an object holding it must be
    /// scanned by the collector.
    pub(super) fn can_hold_pointer(self) -> bool {
        match self {
            Self::Bit | Self::Byte | Self::Int | Self::Real => false,
            Self::Pointer | Self::Word | Self::Formal => true,
        }
    }
}

pub trait LLVMTypes {
    fn to_basic_type<'ctx>(&self, context: &CodeGenContext<'ctx>) -> BasicTypeEnum<'ctx>;
}

impl LLVMTypes for sem_tree::TypeSpec {
    fn to_basic_type<'ctx>(&self, context: &CodeGenContext<'ctx>) -> BasicTypeEnum<'ctx> {
        MachineType::of(self).basic_type(context)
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
