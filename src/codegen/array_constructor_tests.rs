//! Validate that array constructors call the runtime functions documented in `semantic::builtins`.
//!
//! The IR tests pin down the emitted declarations and calls. The execution tests run the generated
//! code in a JIT with a mock runtime, which records every call the compiled program makes.

use std::cell::RefCell;

use inkwell::context::Context;

use super::{CodeGen, CodeGenContext, proc_symbol};
use crate::back_end::setup_target;
use crate::semantic::sem_tree;
use crate::testing::utils::{
    TEST_SLOTS, analyze_str, jit_engine, proc0, snapshot_codegen_context, string_bytes,
};

/// One call that a compiled program made into the mock runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Call {
    Create { low: i64, elem_size: i64 },
    Addh { array: usize, element: u64 },
}
use Call::{Addh, Create};

thread_local! {
    // Thread local because the tests run in parallel and JIT code runs on the calling thread.
    static CALLS: RefCell<Vec<Call>> = const { RefCell::new(Vec::new()) };
}

/// Mock `CLU_RT_array_create`. The handle it returns is 1 for the first array created, 2 for the
/// second, and so on. These are never dereferenced because the mock stores nothing.
///
/// # Safety
///
/// `out` must point to an outcome buffer, as it does when compiled code calls this.
unsafe extern "C" fn mock_create(out: *mut usize, low: i64, elem_size: i64) -> u32 {
    let handle = CALLS.with_borrow_mut(|calls| {
        calls.push(Create { low, elem_size });
        calls
            .iter()
            .filter(|call| matches!(call, Create { .. }))
            .count()
    });
    unsafe { out.write(handle) };
    0
}

/// Mock `CLU_RT_array_constructor_addh`.
///
/// # Safety
///
/// `out` must point to an outcome buffer, as it does when compiled code calls this.
unsafe extern "C" fn mock_addh(out: *mut usize, array: usize, element: u64) -> u32 {
    CALLS.with_borrow_mut(|calls| calls.push(Addh { array, element }));
    unsafe { out.write(array) };
    0
}

/// Compile a source string, checking that both code generation and the LLVM verifier succeed.
/// `test_codegen` can't catch either failure, since it only snapshots whatever IR was produced.
fn compile<'ctx>(src: &str, codegen_ctx: CodeGenContext<'ctx>) -> CodeGenContext<'ctx> {
    let (module, _) = analyze_str(src);
    compile_module(module.expect("source should analyze"), codegen_ctx)
}

fn compile_module<'ctx>(
    module: sem_tree::Module,
    codegen_ctx: CodeGenContext<'ctx>,
) -> CodeGenContext<'ctx> {
    module.codegen(&codegen_ctx).expect("module should compile");
    codegen_ctx
        .module
        .verify()
        .expect("generated module should verify");
    codegen_ctx
}

/// Compile the source, call its no-argument `build` proc against the mock runtime, and pass the
/// returned array handle and the recorded calls to `check`. The check runs while the JIT is still
/// alive, so it can read string constants through the pointers that the program passed.
pub(super) fn run_build(src: &str, check: impl FnOnce(usize, &[Call])) {
    let (module, _) = analyze_str(src);
    run_module(module.expect("source should analyze"), check);
}

/// Like `run_build`, for a semantic tree that was built by hand.
pub(super) fn run_module(module: sem_tree::Module, check: impl FnOnce(usize, &[Call])) {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile_module(
        module,
        CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target()),
    );
    let engine = jit_engine(&codegen_ctx.module);
    let mocks = [
        ("CLU_RT_array_create", mock_create as *const () as usize),
        (
            "CLU_RT_array_constructor_addh",
            mock_addh as *const () as usize,
        ),
    ];
    for (name, address) in mocks {
        if let Some(function) = codegen_ctx.module.get_function(name) {
            engine.add_global_mapping(&function, address);
        }
    }

    CALLS.with_borrow_mut(Vec::clear);
    // SAFETY: every `build` proc in this file takes no arguments and returns an array pointer.
    let returned = unsafe { proc0(&engine, "build")() } as usize;
    let calls = CALLS.with_borrow(Vec::clone);
    check(returned, &calls);
}

#[test]
fn ir_declares_the_runtime_functions_and_chains_the_calls() {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(
        "build = proc() returns (array[int])
             return (array[int]$[5: 10, 20])
         end build",
        snapshot_codegen_context(&llvm_ctx, "clu_module"),
    );

    insta::assert_snapshot!(codegen_ctx.get_ir(), @r###"
    ; ModuleID = 'clu_module'
    source_filename = "clu_module"
    target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
    target triple = "x86_64-unknown-linux-gnu"

    @"CLU_v1_proc_build$9b4cdc7b75c1d04b.value" = constant { ptr, ptr } { ptr @"CLU_v1_proc_build$9b4cdc7b75c1d04b.word", ptr null }
    @CLU_v1_def_build = constant i8 0

    define i32 @"CLU_v1_proc_build$9b4cdc7b75c1d04b"(ptr %out) {
    entry:
      %buffer = alloca [1 x i64], align 8
      %status = call i32 @CLU_RT_array_create(ptr %buffer, i64 5, i64 8)
      switch i32 %status, label %call.bad_status [
        i32 0, label %call.ok
        i32 1, label %call.failure
      ]

    call.failure:                                     ; preds = %entry
      %message = load ptr, ptr %buffer, align 8
      store ptr %message, ptr %out, align 8
      ret i32 1

    call.bad_status:                                  ; preds = %entry
      call void @CLU_RT_bad_status(i32 %status)
      unreachable

    call.ok:                                          ; preds = %entry
      %result = load ptr, ptr %buffer, align 8
      %status1 = call i32 @CLU_RT_array_constructor_addh(ptr %buffer, ptr %result, i64 10)
      switch i32 %status1, label %call.bad_status3 [
        i32 0, label %call.ok4
        i32 1, label %call.failure2
      ]

    call.failure2:                                    ; preds = %call.ok
      %message5 = load ptr, ptr %buffer, align 8
      store ptr %message5, ptr %out, align 8
      ret i32 1

    call.bad_status3:                                 ; preds = %call.ok
      call void @CLU_RT_bad_status(i32 %status1)
      unreachable

    call.ok4:                                         ; preds = %call.ok
      %result6 = load ptr, ptr %buffer, align 8
      %status7 = call i32 @CLU_RT_array_constructor_addh(ptr %buffer, ptr %result6, i64 20)
      switch i32 %status7, label %call.bad_status9 [
        i32 0, label %call.ok10
        i32 1, label %call.failure8
      ]

    call.failure8:                                    ; preds = %call.ok4
      %message11 = load ptr, ptr %buffer, align 8
      store ptr %message11, ptr %out, align 8
      ret i32 1

    call.bad_status9:                                 ; preds = %call.ok4
      call void @CLU_RT_bad_status(i32 %status7)
      unreachable

    call.ok10:                                        ; preds = %call.ok4
      %result12 = load ptr, ptr %buffer, align 8
      store ptr %result12, ptr %out, align 8
      ret i32 0
    }

    declare i32 @CLU_RT_array_create(ptr, i64, i64)

    declare void @CLU_RT_bad_status(i32)

    declare i32 @CLU_RT_array_constructor_addh(ptr, ptr, i64)

    define private i32 @"CLU_v1_proc_build$9b4cdc7b75c1d04b.word"(ptr %out, ptr %inst) {
    entry:
      %status = call i32 @"CLU_v1_proc_build$9b4cdc7b75c1d04b"(ptr %out)
      ret i32 %status
    }
    "###);
}

#[test]
fn ir_declares_each_runtime_function_once_across_procs() {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(
        "first = proc() returns (array[int])
             return (array[int]$[1])
         end first
         second = proc() returns (array[real])
             return (array[real]$[2.5])
         end second",
        snapshot_codegen_context(&llvm_ctx, "clu_module"),
    );

    let ir = codegen_ctx.get_ir();
    assert_eq!(ir.matches("declare i32 @CLU_RT_array_create").count(), 1);
    assert_eq!(
        ir.matches("declare i32 @CLU_RT_array_constructor_addh")
            .count(),
        1
    );
    assert_eq!(ir.matches("call i32 @CLU_RT_array_create").count(), 2);
    assert_eq!(
        ir.matches("call i32 @CLU_RT_array_constructor_addh")
            .count(),
        2
    );
}

#[test]
fn ir_for_an_empty_constructor_does_not_reference_addh() {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(
        "build = proc() returns (array[int])
             return (array[int]$[])
         end build",
        snapshot_codegen_context(&llvm_ctx, "clu_module"),
    );

    assert!(
        !codegen_ctx
            .get_ir()
            .contains("CLU_RT_array_constructor_addh")
    );
}

#[test]
fn elements_are_appended_in_order_to_the_created_array() {
    run_build(
        "build = proc() returns (array[int])
             return (array[int]$[10, 20, 30])
         end build",
        |returned, calls| {
            assert_eq!(returned, 1);
            assert_eq!(
                calls,
                [
                    Create {
                        low: 1,
                        elem_size: 8
                    },
                    Addh {
                        array: 1,
                        element: 10
                    },
                    Addh {
                        array: 1,
                        element: 20
                    },
                    Addh {
                        array: 1,
                        element: 30
                    },
                ]
            );
        },
    );
}

#[test]
fn computed_low_bound_and_elements_are_passed_by_value() {
    run_build(
        "double = proc(x: int) returns (int)
             return (x * 2)
         end double
         build = proc() returns (array[int])
             low: int := -3
             return (array[int]$[low + 1: double(4), low])
         end build",
        |_, calls| {
            assert_eq!(
                calls,
                [
                    Create {
                        low: -2,
                        elem_size: 8
                    },
                    Addh {
                        array: 1,
                        element: 8
                    },
                    Addh {
                        array: 1,
                        element: (-3_i64) as u64
                    },
                ]
            );
        },
    );
}

#[test]
fn empty_constructor_only_creates_the_array() {
    run_build(
        "build = proc() returns (array[int])
             return (array[int]$[7:])
         end build",
        |returned, calls| {
            assert_eq!(returned, 1);
            assert_eq!(
                calls,
                [Create {
                    low: 7,
                    elem_size: 8
                }]
            );
        },
    );
}

#[test]
fn real_elements_are_passed_as_their_bits() {
    run_build(
        "build = proc() returns (array[real])
             x: real := 2.5
             return (array[real]$[1.5, x + 1.0])
         end build",
        |_, calls| {
            assert_eq!(
                calls,
                [
                    Create {
                        low: 1,
                        elem_size: 8
                    },
                    Addh {
                        array: 1,
                        element: 1.5_f64.to_bits()
                    },
                    Addh {
                        array: 1,
                        element: 3.5_f64.to_bits()
                    },
                ]
            );
        },
    );
}

#[test]
fn bool_elements_are_zero_extended() {
    run_build(
        "build = proc() returns (array[bool])
             return (array[bool]$[true, false, 1 < 2])
         end build",
        |_, calls| {
            assert_eq!(
                calls,
                [
                    Create {
                        low: 1,
                        elem_size: 1
                    },
                    Addh {
                        array: 1,
                        element: 1
                    },
                    Addh {
                        array: 1,
                        element: 0
                    },
                    Addh {
                        array: 1,
                        element: 1
                    },
                ]
            );
        },
    );
}

// Only a char above 127 can tell zero extension from sign extension.
#[test]
fn char_elements_are_zero_extended() {
    run_build(
        "build = proc() returns (array[char])
             return (array[char]$['a', '\\351'])
         end build",
        |_, calls| {
            assert_eq!(
                calls,
                [
                    Create {
                        low: 1,
                        elem_size: 1
                    },
                    Addh {
                        array: 1,
                        element: 97
                    },
                    Addh {
                        array: 1,
                        element: 0xE9
                    },
                ]
            );
        },
    );
}

#[test]
fn null_elements_are_passed_as_a_word() {
    run_build(
        "build = proc() returns (array[null])
             return (array[null]$[nil])
         end build",
        |_, calls| {
            assert_eq!(
                calls,
                [
                    Create {
                        low: 1,
                        elem_size: 1
                    },
                    Addh {
                        array: 1,
                        element: 0
                    },
                ]
            );
        },
    );
}

#[test]
fn string_elements_are_passed_as_pointers() {
    run_build(
        r#"build = proc() returns (array[string])
               return (array[string]$["hello"])
           end build"#,
        |_, calls| {
            let [
                Create {
                    low: 1,
                    elem_size: 8,
                },
                Addh { array: 1, element },
            ] = *calls
            else {
                panic!("unexpected runtime calls: {calls:?}");
            };
            // SAFETY: the program passed the address of a global string, which stays alive as
            // long as the JIT does.
            assert_eq!(unsafe { string_bytes(element) }, b"hello");
        },
    );
}

#[test]
fn string_escapes_above_127_are_one_byte_each() {
    run_build(
        r#"build = proc() returns (array[string])
               return (array[string]$["\303\251\200\377"])
           end build"#,
        |_, calls| {
            let [Create { .. }, Addh { array: 1, element }] = *calls else {
                panic!("unexpected runtime calls: {calls:?}");
            };
            // SAFETY: the program passed the address of a global string, which stays alive as
            // long as the JIT does.
            assert_eq!(unsafe { string_bytes(element) }, [0xC3, 0xA9, 0x80, 0xFF]);
        },
    );
}

#[test]
fn string_literals_keep_embedded_and_trailing_nul_bytes() {
    run_build(
        r#"build = proc() returns (array[string])
               return (array[string]$["", "a\000\377\000"])
           end build"#,
        |_, calls| {
            let [
                Create { .. },
                Addh { element: empty, .. },
                Addh { element: nul, .. },
            ] = *calls
            else {
                panic!("unexpected runtime calls: {calls:?}");
            };
            // SAFETY: each address is a global string, and the globals stay alive as long as the
            // JIT does.
            let (empty, nul) = unsafe { (string_bytes(empty), string_bytes(nul)) };
            assert_eq!(empty, b"");
            assert_eq!(nul, [b'a', 0, 0xFF, 0]);
        },
    );
}

#[test]
fn nested_constructors_run_inside_out_and_pass_the_inner_array() {
    run_build(
        "build = proc() returns (array[array[int]])
             return (array[array[int]]$[9: array[int]$[1], array[int]$[2:]])
         end build",
        |returned, calls| {
            assert_eq!(returned, 1);
            assert_eq!(
                calls,
                [
                    // The outer array is created first since it is the innermost call of the
                    // outer nesting, and each element is built just before it is appended.
                    Create {
                        low: 9,
                        elem_size: 8
                    },
                    Create {
                        low: 1,
                        elem_size: 8
                    },
                    Addh {
                        array: 2,
                        element: 1
                    },
                    Addh {
                        array: 1,
                        element: 2
                    },
                    Create {
                        low: 2,
                        elem_size: 8
                    },
                    Addh {
                        array: 1,
                        element: 3
                    },
                ]
            );
        },
    );
}

#[test]
fn constructors_in_arguments_and_statements_call_the_runtime() {
    run_build(
        "first = proc(a: array[int]) returns (array[int])
             return (a)
         end first
         build = proc() returns (array[int])
             x: array[int] := array[int]$[1]
             if true then
                 x := first(array[int]$[2])
             end
             return (x)
         end build",
        |returned, calls| {
            assert_eq!(returned, 2);
            assert_eq!(
                calls,
                [
                    Create {
                        low: 1,
                        elem_size: 8
                    },
                    Addh {
                        array: 1,
                        element: 1
                    },
                    Create {
                        low: 1,
                        elem_size: 8
                    },
                    Addh {
                        array: 2,
                        element: 2
                    },
                ]
            );
        },
    );
}

/// Each element adds a call to the chain, so this fails with a stack overflow if any compiler pass
/// recurses once per element. Test threads have a small stack, so the crash shows up early.
#[test]
fn large_flat_constructor_compiles_and_appends_every_element() {
    const ELEMENTS: u64 = 20_000;
    let elements: Vec<_> = (0..ELEMENTS).map(|i| i.to_string()).collect();
    let src = format!(
        "build = proc() returns (array[int])
             return (array[int]$[{}])
         end build",
        elements.join(", ")
    );

    run_build(&src, |returned, calls| {
        assert_eq!(returned, 1);
        let (create, appends) = calls.split_first().expect("should create the array");
        assert_eq!(
            *create,
            Create {
                low: 1,
                elem_size: 8
            }
        );
        let expected: Vec<_> = (0..ELEMENTS)
            .map(|element| Addh { array: 1, element })
            .collect();
        assert!(appends == expected, "elements were not appended in order");
    });
}

#[test]
fn clu_proc_spelled_like_a_runtime_symbol_is_a_different_function() {
    let llvm_ctx = Context::create();
    let src = "CLU_RT_array_constructor_addh = proc(a: array[int], word: int) returns (array[int])
                   return (a)
               end CLU_RT_array_constructor_addh
               build = proc() returns (array[int])
                   return (CLU_RT_array_constructor_addh(array[int]$[1], 2))
               end build";
    let ir = compile(src, snapshot_codegen_context(&llvm_ctx, "clu_module")).get_ir();
    assert!(ir.lines().any(|line| {
        line.starts_with("define i32 @\"CLU_v1_proc_clu_rt_array_constructor_addh$")
            && line.ends_with("(ptr %out, ptr %a, i64 %word) {")
    }));
    assert!(ir.contains("declare i32 @CLU_RT_array_constructor_addh(ptr, ptr, i64)"));

    // Only the constructor's element reaches the runtime. The explicit call runs the CLU proc.
    run_build(src, |returned, calls| {
        assert_eq!(returned, 1);
        assert_eq!(
            calls,
            [
                Create {
                    low: 1,
                    elem_size: 8
                },
                Addh {
                    array: 1,
                    element: 1
                },
            ]
        );
    });
}

/// A message in libcluck's string layout, for the failing mock.
#[repr(C)]
struct Message {
    size: i64,
    bytes: [u8; 6],
}

static OUT_OF_ROOM: Message = Message {
    size: 6,
    bytes: *b"no fit",
};

/// Mock `CLU_RT_array_create` that signals failure.
///
/// # Safety
///
/// `out` must point to an outcome buffer, as it does when compiled code calls this.
unsafe extern "C" fn failing_create(out: *mut usize, _low: i64, _elem_size: i64) -> u32 {
    unsafe { out.write(&OUT_OF_ROOM as *const Message as usize) };
    1
}

#[test]
fn a_failure_from_the_runtime_reaches_the_caller() {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(
        "build = proc() returns (array[int])
             return (array[int]$[1, 2])
         end build",
        CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target()),
    );
    let engine = jit_engine(&codegen_ctx.module);
    let create = codegen_ctx
        .module
        .get_function("CLU_RT_array_create")
        .unwrap();
    engine.add_global_mapping(&create, failing_create as *const () as usize);
    // No append runs after the failure, so CLU_RT_array_constructor_addh is never called.
    let addh = codegen_ctx
        .module
        .get_function("CLU_RT_array_constructor_addh")
        .unwrap();
    engine.add_global_mapping(&addh, mock_addh as *const () as usize);

    CALLS.with_borrow_mut(Vec::clear);
    let mut slots = [0u64; TEST_SLOTS];
    // SAFETY: build takes no arguments and has one result.
    let status = unsafe {
        engine
            .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol("build"))
            .unwrap()
            .call(slots.as_mut_ptr())
    };
    assert_eq!(status, 1);
    // SAFETY: slot 0 holds the address of OUT_OF_ROOM.
    assert_eq!(unsafe { string_bytes(slots[0]) }, b"no fit");
    assert!(CALLS.with_borrow(Vec::is_empty));
}
