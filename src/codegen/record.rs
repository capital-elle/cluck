//! Code generation for record and struct constructors (`T${...}`).
//!
//! A record or struct is a heap-allocated array of `field_count` 8-byte `clu_slot`s in canonical
//! lexicographic field-name order, using the same per-slot encoding as outcome buffers.

use inkwell::values::{AnyValue, AnyValueEnum, BasicValueEnum, PointerValue};

use super::builtin::emit_builtin;
use super::error::CodeGenError;
use super::outcome::{self, store_slot};
use super::typespec::LLVMTypes;
use super::{CodeGen, CodeGenContext};
use crate::semantic::builtins::{ResolvedOp, RECORD_CONSTRUCTOR_NEW, STRUCT_CONSTRUCTOR_NEW};
use crate::semantic::sem_tree::{Field, FieldInit, Fields, TypeSpec};

/// Returns `true` when every field of a record or struct is scalar and cannot hold a GC pointer.
pub(super) fn is_pointer_free(fields: &Fields) -> bool {
    fields.iter().all(|field| match field.typ {
        TypeSpec::Null | TypeSpec::Bool | TypeSpec::Int | TypeSpec::Real | TypeSpec::Char => true,
        TypeSpec::String
        | TypeSpec::Array(_)
        | TypeSpec::Record(_)
        | TypeSpec::Struct(_)
        | TypeSpec::Stream => false,
    })
}

/// Address of canonical field `index` inside a record or struct object.
pub(super) fn field_address<'ctx>(
    object: PointerValue<'ctx>,
    index: u32,
    context: &CodeGenContext<'ctx>,
) -> Result<PointerValue<'ctx>, CodeGenError> {
    outcome::slot(object, index, context)
}

/// Store `value` of type `typ` into canonical field `index` of `object`.
pub(super) fn store_field<'ctx>(
    object: PointerValue<'ctx>,
    index: u32,
    value: BasicValueEnum<'ctx>,
    typ: &TypeSpec,
    context: &CodeGenContext<'ctx>,
) -> Result<(), CodeGenError> {
    let address = field_address(object, index, context)?;
    store_slot(address, 0, value, typ, context)
}

/// Generate code for `typ${ field, ... }` (CLU §§10.6.3–10.6.4).
///
/// Field initializers are evaluated left-to-right (once per field name even when grouped), then
/// the object is allocated via libcluck, and finally each value is stored into its canonical slot.
pub(super) fn codegen_field_constructor<'ctx>(
    typ: &TypeSpec,
    fields: &[FieldInit],
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    let (spec_fields, alloc_op) = match typ {
        TypeSpec::Record(fields) => (fields, &RECORD_CONSTRUCTOR_NEW),
        TypeSpec::Struct(fields) => (fields, &STRUCT_CONSTRUCTOR_NEW),
        _ => {
            return Err(CodeGenError::BuildFailed(
                "field constructor target must be a record or struct".to_owned(),
            ));
        }
    };
    let field_slice = spec_fields.as_slice();
    if field_slice.is_empty() {
        return Err(CodeGenError::BuildFailed(
            "record or struct type has no fields".to_owned(),
        ));
    }
    let field_count_u32 = u32::try_from(field_slice.len())
        .map_err(|_| CodeGenError::BuildFailed("too many record or struct fields".to_owned()))?;
    validate_field_coverage(field_slice, fields)?;

    let resolved_alloc = ResolvedOp::new(alloc_op, typ.clone()).ok_or_else(|| {
        CodeGenError::BuildFailed("constructor allocator did not match target type".to_owned())
    })?;

    // CLU §§10.6.3–10.6.4: grouped field names evaluate their initializer once per name in
    // left-to-right source order before creating the object, matching `create(arg1, ..., argn)`.
    let mut evaluated = Vec::with_capacity(field_slice.len());
    for group in fields {
        for &index in &group.indices {
            let value = group.value.codegen(context)?;
            let basic = BasicValueEnum::try_from(value).map_err(|_| {
                CodeGenError::BuildFailed(
                    "field initializer did not produce a basic LLVM value".to_owned(),
                )
            })?;
            let expected_ty = field_slice[index].typ.to_basic_type(context);
            if basic.get_type() != expected_ty {
                return Err(CodeGenError::BuildFailed(format!(
                    "field '{}' initializer produced LLVM type {:?}, expected {:?}",
                    field_slice[index].name,
                    basic.get_type(),
                    expected_ty
                )));
            }
            evaluated.push((index as u32, basic));
        }
    }

    let count_val = context
        .context
        .i64_type()
        .const_int(u64::from(field_count_u32), false)
        .as_any_value_enum();
    let pointer_free_val = context
        .context
        .bool_type()
        .const_int(u64::from(is_pointer_free(spec_fields)), false)
        .as_any_value_enum();
    let object = emit_builtin(&resolved_alloc, &[count_val, pointer_free_val], context)?
        .into_pointer_value();

    for (index, value) in evaluated {
        store_field(
            object,
            index,
            value,
            &field_slice[index as usize].typ,
            context,
        )?;
    }

    Ok(object.as_any_value_enum())
}

fn validate_field_coverage(
    field_slice: &[Field],
    fields: &[FieldInit],
) -> Result<(), CodeGenError> {
    let field_count = field_slice.len();
    let mut seen = vec![false; field_count];
    for group in fields {
        if group.indices.is_empty() {
            return Err(CodeGenError::BuildFailed(
                "field constructor group has no target fields".to_owned(),
            ));
        }
        for &index in &group.indices {
            let Some(slot) = seen.get_mut(index) else {
                return Err(CodeGenError::BuildFailed(format!(
                    "field index {index} out of bounds for {field_count} fields"
                )));
            };
            if *slot {
                return Err(CodeGenError::BuildFailed(format!(
                    "duplicate field index {index} in constructor"
                )));
            }
            if group.value.typ != field_slice[index].typ {
                return Err(CodeGenError::BuildFailed(format!(
                    "field '{}' initializer has type {}, expected {}",
                    field_slice[index].name, group.value.typ, field_slice[index].typ
                )));
            }
            *slot = true;
        }
    }
    if seen.iter().any(|&present| !present) {
        return Err(CodeGenError::BuildFailed(
            "field constructor does not initialize every field".to_owned(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::alloc::{alloc_zeroed, dealloc, Layout};
    use std::cell::RefCell;
    use std::sync::Arc;

    use inkwell::context::Context;

    use super::*;
    use crate::codegen::outcome::{FAILURE, NORMAL};
    use crate::semantic::sem_tree::{
        Expression, Field, Module, Primary, Procedure, RoutineBody, Statement, TopLevelItem,
        TypedExpression,
    };
    use crate::testing::utils::{analyze_str, jit_engine, snapshot_codegen_context, string_bytes};

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct AllocCall {
        kind: &'static str,
        field_count: i64,
        pointer_free: u8,
    }

    // Matches libcluck's `RuntimeString` layout with 8-byte alignment for `size`.
    #[repr(C)]
    struct MockOomMessage {
        size: i64,
        bytes: [u8; 13],
    }

    static MOCK_OOM_MESSAGE: MockOomMessage = MockOomMessage {
        size: 13,
        bytes: *b"out of memory",
    };

    struct MockState {
        calls: Vec<AllocCall>,
        fail_next: bool,
        allocations: Vec<(*mut u8, Layout)>,
    }

    impl MockState {
        fn new() -> Self {
            Self {
                calls: Vec::new(),
                fail_next: false,
                allocations: Vec::new(),
            }
        }
    }

    impl Drop for MockState {
        fn drop(&mut self) {
            for (ptr, layout) in self.allocations.drain(..) {
                // SAFETY: each `(ptr, layout)` came from `alloc_zeroed(layout)` in `mock_alloc`.
                unsafe { dealloc(ptr, layout) };
            }
        }
    }

    thread_local! {
        static MOCK: RefCell<MockState> = RefCell::new(MockState::new());
    }

    unsafe fn mock_alloc(
        kind: &'static str,
        out: *mut u64,
        field_count: i64,
        pointer_free: u8,
    ) -> u32 {
        MOCK.with_borrow_mut(|state| {
            state.calls.push(AllocCall {
                kind,
                field_count,
                pointer_free,
            });
            if state.fail_next {
                state.fail_next = false;
                // SAFETY: `out` points to the caller's outcome buffer with at least one slot.
                unsafe { *out = std::ptr::addr_of!(MOCK_OOM_MESSAGE) as u64 };
                return FAILURE as u32;
            }
            assert!(field_count > 0);
            let layout = Layout::array::<u64>(field_count as usize).expect("valid slot layout");
            // SAFETY: `layout` has non-zero size because `field_count > 0`.
            let ptr = unsafe { alloc_zeroed(layout) };
            assert!(!ptr.is_null(), "mock allocation failed");
            state.allocations.push((ptr, layout));
            // SAFETY: `out` points to the caller's outcome buffer with at least one slot.
            unsafe { *out = ptr as u64 };
            NORMAL as u32
        })
    }

    unsafe extern "C" fn mock_record_new(out: *mut u64, field_count: i64, pointer_free: u8) -> u32 {
        // SAFETY: delegated from JIT-compiled CLU code under the outcome buffer ABI.
        unsafe { mock_alloc("record", out, field_count, pointer_free) }
    }

    unsafe extern "C" fn mock_struct_new(out: *mut u64, field_count: i64, pointer_free: u8) -> u32 {
        // SAFETY: delegated from JIT-compiled CLU code under the outcome buffer ABI.
        unsafe { mock_alloc("struct", out, field_count, pointer_free) }
    }

    fn fields(defs: &[(&str, TypeSpec)]) -> Arc<Fields> {
        Arc::new(
            Fields::new(
                defs.iter()
                    .map(|(name, typ)| Field {
                        name: (*name).to_owned(),
                        typ: typ.clone(),
                    })
                    .collect(),
            )
            .unwrap(),
        )
    }

    #[test]
    fn pointer_free_classification_matches_gc_requirements() {
        let all_scalars = fields(&[
            ("a", TypeSpec::Null),
            ("b", TypeSpec::Bool),
            ("c", TypeSpec::Int),
            ("d", TypeSpec::Real),
            ("e", TypeSpec::Char),
        ]);
        assert!(is_pointer_free(&all_scalars));

        let inner_scalar_record = TypeSpec::Record(fields(&[("x", TypeSpec::Int)]));
        let inner_scalar_struct = TypeSpec::Struct(fields(&[("x", TypeSpec::Int)]));

        for pointer_type in [
            TypeSpec::String,
            TypeSpec::Array(Arc::new(TypeSpec::Int)),
            inner_scalar_record,
            inner_scalar_struct,
            TypeSpec::Stream,
        ] {
            let mixed = fields(&[("n", TypeSpec::Int), ("p", pointer_type.clone())]);
            assert!(
                !is_pointer_free(&mixed),
                "{pointer_type} must require scanned GC allocation"
            );
        }
    }

    #[test]
    fn malformed_hand_built_field_constructors_fail_without_panicking() {
        let point_fields = fields(&[("x", TypeSpec::Int), ("y", TypeSpec::Int)]);
        let point = TypeSpec::Record(point_fields);
        let int_lit = |n| TypedExpression {
            typ: TypeSpec::Int,
            exp: Expression::Primary(Primary::IntLiteral(n)),
        };
        let returning = |typ: TypeSpec, primary: Primary| Module {
            components: vec![TopLevelItem::Procedure(Procedure {
                name: "build".to_owned(),
                arg_list: vec![],
                returns: vec![typ.clone()],
                body: RoutineBody {
                    own_vars: vec![],
                    statements: vec![Statement::Return(vec![TypedExpression {
                        typ,
                        exp: Expression::Primary(primary),
                    }])],
                },
            })],
            external_prototypes: vec![],
        };

        let cases = [
            // Non-record/struct target.
            returning(
                TypeSpec::Int,
                Primary::FieldConstructor {
                    typ: TypeSpec::Int,
                    fields: vec![FieldInit {
                        indices: vec![0],
                        value: int_lit(1),
                    }],
                },
            ),
            // Empty group indices.
            returning(
                point.clone(),
                Primary::FieldConstructor {
                    typ: point.clone(),
                    fields: vec![FieldInit {
                        indices: vec![],
                        value: int_lit(1),
                    }],
                },
            ),
            // Out-of-bounds index.
            returning(
                point.clone(),
                Primary::FieldConstructor {
                    typ: point.clone(),
                    fields: vec![
                        FieldInit {
                            indices: vec![0],
                            value: int_lit(1),
                        },
                        FieldInit {
                            indices: vec![5],
                            value: int_lit(2),
                        },
                    ],
                },
            ),
            // Duplicate index.
            returning(
                point.clone(),
                Primary::FieldConstructor {
                    typ: point.clone(),
                    fields: vec![FieldInit {
                        indices: vec![0, 0],
                        value: int_lit(1),
                    }],
                },
            ),
            // Missing field index.
            returning(
                point.clone(),
                Primary::FieldConstructor {
                    typ: point.clone(),
                    fields: vec![FieldInit {
                        indices: vec![0],
                        value: int_lit(1),
                    }],
                },
            ),
            // Semantic type mismatch: real initializer for an int field.
            returning(
                point.clone(),
                Primary::FieldConstructor {
                    typ: point,
                    fields: vec![
                        FieldInit {
                            indices: vec![0],
                            value: TypedExpression {
                                typ: TypeSpec::Real,
                                exp: Expression::Primary(Primary::RealLiteral(1.5)),
                            },
                        },
                        FieldInit {
                            indices: vec![1],
                            value: int_lit(2),
                        },
                    ],
                },
            ),
            // Semantic type mismatch: real initializer for a bool field.
            returning(
                TypeSpec::Record(fields(&[("flag", TypeSpec::Bool)])),
                Primary::FieldConstructor {
                    typ: TypeSpec::Record(fields(&[("flag", TypeSpec::Bool)])),
                    fields: vec![FieldInit {
                        indices: vec![0],
                        value: TypedExpression {
                            typ: TypeSpec::Real,
                            exp: Expression::Primary(Primary::RealLiteral(1.5)),
                        },
                    }],
                },
            ),
            // Semantic type mismatch whose LLVM type matches (`null` and `bool` both lower to `i1`).
            returning(
                TypeSpec::Record(fields(&[("flag", TypeSpec::Bool)])),
                Primary::FieldConstructor {
                    typ: TypeSpec::Record(fields(&[("flag", TypeSpec::Bool)])),
                    fields: vec![FieldInit {
                        indices: vec![0],
                        value: TypedExpression {
                            typ: TypeSpec::Null,
                            exp: Expression::Primary(Primary::Nil),
                        },
                    }],
                },
            ),
            // LLVM value type mismatch: declared Bool but emits f64.
            returning(
                TypeSpec::Record(fields(&[("flag", TypeSpec::Bool)])),
                Primary::FieldConstructor {
                    typ: TypeSpec::Record(fields(&[("flag", TypeSpec::Bool)])),
                    fields: vec![FieldInit {
                        indices: vec![0],
                        value: TypedExpression {
                            typ: TypeSpec::Bool,
                            exp: Expression::Primary(Primary::RealLiteral(1.5)),
                        },
                    }],
                },
            ),
        ];

        for module in cases {
            let llvm = Context::create();
            let ctx = snapshot_codegen_context(&llvm, "clu_module");
            assert!(matches!(
                module.codegen(&ctx),
                Err(CodeGenError::BuildFailed(_))
            ));
        }
    }

    fn run_jit_build(src: &str, fail_alloc: bool, check: impl FnOnce(u32, u64, &[AllocCall])) {
        let (module, _) = analyze_str(src);
        let module = module.expect("source should analyze");
        let llvm = Context::create();
        let ctx = snapshot_codegen_context(&llvm, "clu_module");
        module.codegen(&ctx).expect("source should compile");
        ctx.module.verify().expect("module should verify");

        let engine = jit_engine(&ctx.module);
        for (name, addr) in [
            (
                "CLU_RT_record_constructor_new",
                mock_record_new as *const () as usize,
            ),
            (
                "CLU_RT_struct_constructor_new",
                mock_struct_new as *const () as usize,
            ),
        ] {
            if let Some(func) = ctx.module.get_function(name) {
                engine.add_global_mapping(&func, addr);
            }
        }

        MOCK.with_borrow_mut(|state| {
            *state = MockState::new();
            state.fail_next = fail_alloc;
        });

        let mut out = [0u64; 1];
        // SAFETY: `CLU_proc_build` takes `ptr %out` and returns `i32` status.
        let status = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64) -> u32>("CLU_proc_build")
                .expect("CLU_proc_build should exist")
                .call(out.as_mut_ptr())
        };
        let calls = MOCK.with_borrow(|state| state.calls.clone());
        // Run `check` while `engine` and `MOCK` are alive so pointers to JIT globals stay valid.
        check(status, out[0], &calls);
    }

    #[test]
    fn fields_land_in_canonical_slots_with_correct_encoding_and_gc_flag() {
        // Canonical order: a (bool), b (char), c (int), d (null), e (real), f (string).
        let src = r#"
            bag = struct[f: string, d: null, e: real, c: int, b: char, a: bool]
            build = proc() returns (bag)
                return (bag${e: 2.5, a: true, f: "hi", c: -42, d: nil, b: 'Z'})
            end build
        "#;
        run_jit_build(src, false, |status, ptr, calls| {
            assert_eq!(status, NORMAL as u32);
            assert_eq!(
                calls,
                [AllocCall {
                    kind: "struct",
                    field_count: 6,
                    pointer_free: 0,
                }]
            );
            // SAFETY: `ptr` points to our mock buffer of 16 u64 slots kept alive in `MOCK`.
            let slots = unsafe { std::slice::from_raw_parts(ptr as *const u64, 6) };
            assert_eq!(slots[0], 1); // a: bool true, upper 7 bytes stay zero
            assert_eq!(slots[1], u64::from(b'Z')); // b: char 'Z', upper 7 bytes stay zero
            assert_eq!(slots[2] as i64, -42); // c: int -42
            assert_eq!(slots[3], 0); // d: null nil
            assert_eq!(f64::from_bits(slots[4]), 2.5); // e: real 2.5
                                                       // SAFETY: slot 5 holds the constant string literal pointer emitted in the JIT module.
            assert_eq!(unsafe { string_bytes(slots[5]) }, b"hi");
        });
    }

    #[test]
    fn scalar_only_record_uses_pointer_free_allocation_and_oom_propagates() {
        let src = r#"
            point = record[y, x: int]
            build = proc() returns (point)
                return (point${y: 20, x: 10})
            end build
        "#;
        run_jit_build(src, false, |status, ptr, calls| {
            assert_eq!(status, NORMAL as u32);
            assert_eq!(
                calls,
                [AllocCall {
                    kind: "record",
                    field_count: 2,
                    pointer_free: 1,
                }]
            );
            // SAFETY: `ptr` points to our mock buffer of 16 u64 slots kept alive in `MOCK`.
            let slots = unsafe { std::slice::from_raw_parts(ptr as *const u64, 2) };
            assert_eq!(slots[0] as i64, 10); // canonical slot 0 is `x`
            assert_eq!(slots[1] as i64, 20); // canonical slot 1 is `y`
        });

        // Allocation failure must propagate `failure("out of memory")` without storing.
        run_jit_build(src, true, |fail_status, msg_ptr, fail_calls| {
            assert_eq!(fail_status, FAILURE as u32);
            assert_eq!(fail_calls.len(), 1);
            // SAFETY: `msg_ptr` points to `MockState::oom_message` in `RuntimeString` layout.
            assert_eq!(unsafe { string_bytes(msg_ptr) }, b"out of memory");
        });
    }
}
