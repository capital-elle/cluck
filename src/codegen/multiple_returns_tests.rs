//! Validate how procs with several results are lowered and that each result reaches the caller.
//!
//! The execution tests don't call a multi-result proc from Rust, because how LLVM returns a struct
//! by value need not match the C ABI. Instead, `with_result` adds a probe function to the module
//! that calls the proc, extracts one result, and widens it to an i64.
//!
//! The source can call `stamp(n)`, which creates an empty array with low bound `n` through a mock
//! runtime. Each test sees the low bounds in call order, which shows how often and in what order
//! the returned expressions ran.

use std::cell::RefCell;
use std::ffi::{c_char, CStr};

use inkwell::context::Context;
use inkwell::types::BasicTypeEnum;
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum};
use inkwell::OptimizationLevel;

use super::{CodeGen, CodeGenContext};
use crate::back_end::setup_target;
use crate::semantic::library::Library;
use crate::testing::utils::{
    analyze_str, analyze_with_library, register_str, snapshot_codegen_context,
};

const STAMP: &str = "stamp = proc (n: int) returns (array[int])
                         return (array[int]$[n:])
                     end stamp";

thread_local! {
    // Thread local because the tests run in parallel and JIT code runs on the calling thread.
    static STAMPS: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
}

/// Mock `CLU_RT_array_create`. The handle it returns is 1 for the first array created, 2 for the
/// second, and so on. These are never dereferenced.
extern "C" fn mock_create(low: i64, _elem_size: i64) -> usize {
    STAMPS.with_borrow_mut(|stamps| {
        stamps.push(low);
        stamps.len()
    })
}

/// Compile a source string, checking that both code generation and the LLVM verifier succeed.
fn compile<'ctx>(src: &str, codegen_ctx: CodeGenContext<'ctx>) -> CodeGenContext<'ctx> {
    let (module, _) = analyze_str(src);
    module
        .expect("source should analyze")
        .codegen(&codegen_ctx)
        .expect("source should compile");
    codegen_ctx
        .module
        .verify()
        .expect("generated module should verify");
    codegen_ctx
}

/// Compile `src` with `stamp` available, call `callee` with the given int arguments, and pass
/// result number `index` of that call to `check` as a 64-bit pattern, along with the low bounds
/// that `stamp` was called with. Integers are zero-extended, reals keep their IEEE bits, and
/// pointers become addresses. `check` runs while the JIT is alive, so it can read through them.
fn with_result(src: &str, callee: &str, args: &[i64], index: u32, check: impl FnOnce(u64, &[i64])) {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(
        &format!("{STAMP}\n{src}"),
        CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target()),
    );
    let i64_type = llvm_ctx.i64_type();
    let function = codegen_ctx
        .module
        .get_function(callee)
        .expect("source should define the callee");
    let probe = codegen_ctx
        .module
        .add_function("probe", i64_type.fn_type(&[], false), None);
    let builder = llvm_ctx.create_builder();
    builder.position_at_end(llvm_ctx.append_basic_block(probe, "entry"));
    let args: Vec<BasicMetadataValueEnum> = args
        .iter()
        .map(|&arg| i64_type.const_int(arg as u64, true).into())
        .collect();
    let results = builder
        .build_call(function, &args, "results")
        .unwrap()
        .try_as_basic_value()
        .basic()
        .expect("callee should return a value");
    let result = match results {
        BasicValueEnum::StructValue(results) => builder
            .build_extract_value(results, index, "result")
            .unwrap(),
        single => {
            assert_eq!(index, 0, "a single-result proc has only result 0");
            single
        }
    };
    let widened = match result.get_type() {
        BasicTypeEnum::IntType(_) => builder
            .build_int_z_extend_or_bit_cast(result.into_int_value(), i64_type, "widened")
            .unwrap(),
        BasicTypeEnum::FloatType(_) => builder
            .build_bit_cast(result, i64_type, "widened")
            .unwrap()
            .into_int_value(),
        BasicTypeEnum::PointerType(_) => builder
            .build_ptr_to_int(result.into_pointer_value(), i64_type, "widened")
            .unwrap(),
        other => panic!("with_result does not handle {other:?}"),
    };
    builder.build_return(Some(&widened)).unwrap();
    codegen_ctx
        .module
        .verify()
        .expect("module with probe should verify");

    let engine = codegen_ctx
        .module
        .create_jit_execution_engine(OptimizationLevel::None)
        .expect("JIT should start");
    if let Some(create) = codegen_ctx.module.get_function("CLU_RT_array_create") {
        engine.add_global_mapping(&create, mock_create as *const () as usize);
    }
    STAMPS.with_borrow_mut(Vec::clear);
    // SAFETY: probe takes no arguments and returns an i64.
    let result = unsafe {
        engine
            .get_function::<unsafe extern "C" fn() -> u64>("probe")
            .expect("probe should be defined")
            .call()
    };
    STAMPS.with_borrow(|stamps| check(result, stamps));
}

/// Like `with_result`, for tests that only need the result's bits.
fn result_of(src: &str, callee: &str, args: &[i64], index: u32) -> u64 {
    let mut out = None;
    with_result(src, callee, args, index, |result, _| out = Some(result));
    out.expect("check should run")
}

const DIVMOD: &str = "divmod = proc (a, b: int) returns (int, int)
                          return (a / b, a // b)
                      end divmod";

#[test]
fn ir_returns_several_results_as_a_struct() {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(DIVMOD, snapshot_codegen_context(&llvm_ctx, "clu_module"));

    insta::assert_snapshot!(codegen_ctx.get_ir(), @r#"
    ; ModuleID = 'clu_module'
    source_filename = "clu_module"
    target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
    target triple = "x86_64-unknown-linux-gnu"

    define { i64, i64 } @divmod(i64 %a, i64 %b) {
    entry:
      %a1 = alloca i64, align 8
      store i64 %a, ptr %a1, align 8
      %b2 = alloca i64, align 8
      store i64 %b, ptr %b2, align 8
      %a3 = load i64, ptr %a1, align 8
      %b4 = load i64, ptr %b2, align 8
      %div = sdiv i64 %a3, %b4
      %a5 = load i64, ptr %a1, align 8
      %b6 = load i64, ptr %b2, align 8
      %rem = srem i64 %a5, %b6
      %mrv = insertvalue { i64, i64 } poison, i64 %div, 0
      %mrv7 = insertvalue { i64, i64 } %mrv, i64 %rem, 1
      ret { i64, i64 } %mrv7
    }
    "#);
}

#[test]
fn external_multi_result_procs_are_declared_with_a_struct_return() {
    let mut lib = Library::new();
    register_str(
        &mut lib,
        "pair.clu",
        "pair = proc () returns (int, bool)
             return (1, true)
         end pair",
    )
    .expect("pair should register");
    let module = analyze_with_library(
        "start_up = proc () returns (int)
             pair()
             return (0)
         end start_up",
        "start_up.clu",
        &mut lib,
    )
    .expect("start_up should analyze");
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    module
        .codegen(&codegen_ctx)
        .expect("start_up should compile");
    codegen_ctx
        .module
        .verify()
        .expect("generated module should verify");

    insta::assert_snapshot!(codegen_ctx.get_ir(), @r#"
    ; ModuleID = 'clu_module'
    source_filename = "clu_module"
    target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
    target triple = "x86_64-unknown-linux-gnu"

    declare { i64, i1 } @pair()

    define i64 @start_up() {
    entry:
      %call = call { i64, i1 } @pair()
      ret i64 0
    }
    "#);
}

#[test]
fn every_result_reaches_the_caller() {
    assert_eq!(result_of(DIVMOD, "divmod", &[17, 5], 0), 3);
    assert_eq!(result_of(DIVMOD, "divmod", &[17, 5], 1), 2);
}

#[test]
fn results_keep_their_own_types() {
    let src = "describe = proc (n: int) returns (int, bool, char, real)
                   return (n * 2, n > 0, 'z', 1.5)
               end describe";
    assert_eq!(result_of(src, "describe", &[21], 0), 42);
    assert_eq!(result_of(src, "describe", &[21], 1), 1);
    assert_eq!(result_of(src, "describe", &[-1], 1), 0);
    assert_eq!(result_of(src, "describe", &[21], 2), u64::from(b'z'));
    assert_eq!(result_of(src, "describe", &[21], 3), 1.5f64.to_bits());
}

#[test]
fn later_results_are_evaluated() {
    let src = "square = proc (n: int) returns (int)
                   return (n * n)
               end square

               first_and_square = proc (n: int) returns (int, int)
                   return (n, square(n + 1))
               end first_and_square";
    assert_eq!(result_of(src, "first_and_square", &[4], 0), 4);
    assert_eq!(result_of(src, "first_and_square", &[4], 1), 25);
}

#[test]
fn results_return_from_inside_nested_control_flow() {
    let src = "first_square_above = proc (limit: int) returns (int, int)
                   i: int := 1
                   while true do
                       if i * i > limit then
                           return (i, i * i)
                       end
                       i := i + 1
                   end
                   return (0, 0)
               end first_square_above";
    assert_eq!(result_of(src, "first_square_above", &[50], 0), 8);
    assert_eq!(result_of(src, "first_square_above", &[50], 1), 64);
}

#[test]
fn a_call_statement_discards_every_result() {
    let src = format!(
        "{DIVMOD}
         seven = proc () returns (int)
             divmod(1, 1)
             return (7)
         end seven"
    );
    assert_eq!(result_of(&src, "seven", &[], 0), 7);
}

#[test]
fn a_bare_return_compiles_in_a_proc_without_results() {
    let llvm_ctx = Context::create();
    compile(
        "stop = proc ()
             return
         end stop",
        snapshot_codegen_context(&llvm_ctx, "clu_module"),
    );
}

#[test]
fn results_are_evaluated_once_from_left_to_right() {
    let src = "three = proc () returns (array[int], array[int], array[int])
                   return (stamp(10), stamp(20), stamp(30))
               end three";
    for (index, handle) in [(0, 1), (1, 2), (2, 3)] {
        with_result(src, "three", &[], index, |result, stamps| {
            assert_eq!(stamps, [10, 20, 30]);
            assert_eq!(result, handle);
        });
    }
}

#[test]
fn short_circuit_results_skip_only_their_own_operands() {
    let src = "touch = proc (n: int) returns (bool)
                   stamp(n)
                   return (true)
               end touch

               both = proc (a: int) returns (bool, int, bool)
                   return (a > 0 cand touch(1), a, a > 0 cor touch(2))
               end both";
    with_result(src, "both", &[5], 0, |result, stamps| {
        assert_eq!(result, 1);
        assert_eq!(stamps, [1]);
    });
    with_result(src, "both", &[5], 2, |result, _| assert_eq!(result, 1));
    with_result(src, "both", &[0], 0, |result, stamps| {
        assert_eq!(result, 0);
        assert_eq!(stamps, [2]);
    });
    assert_eq!(result_of(src, "both", &[0], 1), 0);
    assert_eq!(result_of(src, "both", &[0], 2), 1);
}

#[test]
fn many_results_all_reach_the_caller() {
    let src = "nine = proc (n: int) returns (int, int, int, int, int, int, int, int, int)
                   return (n, n + 1, n + 2, n + 3, n + 4, n + 5, n + 6, n + 7, n + 8)
               end nine";
    for index in 0..9 {
        assert_eq!(
            result_of(src, "nine", &[100], index),
            100 + u64::from(index)
        );
    }
}

#[test]
fn pointer_null_and_edge_results_keep_their_values() {
    let src = r#"misc = proc () returns (null, string, char, int, array[int])
                     return (nil, "hi", '\377', -5, stamp(7))
                 end misc"#;
    with_result(src, "misc", &[], 1, |result, _| {
        // SAFETY: the JIT is alive, and string literals end with a NUL byte.
        let string = unsafe { CStr::from_ptr(result as usize as *const c_char) };
        assert_eq!(string.to_bytes(), b"hi");
    });
    assert_eq!(result_of(src, "misc", &[], 2), 0o377);
    assert_eq!(result_of(src, "misc", &[], 3), (-5i64) as u64);
    with_result(src, "misc", &[], 4, |result, stamps| {
        assert_eq!(stamps, [7]);
        assert_eq!(result, 1);
    });
}
