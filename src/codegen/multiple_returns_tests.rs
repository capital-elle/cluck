//! Validate how procs with several results are lowered and that each result reaches the caller.
//!
//! A routine stores result `k` in slot `k` of its caller's outcome buffer. The execution tests
//! call a proc from Rust with a zeroed buffer, so a narrow result reads back zero-extended.
//!
//! The source can call `stamp(n)`, which creates an empty array with low bound `n` through a mock
//! runtime. Each test sees the low bounds in call order, which shows how often and in what order
//! the returned expressions ran.

use std::cell::RefCell;

use inkwell::context::Context;

use super::{CodeGen, CodeGenContext, proc_symbol};
use crate::back_end::setup_target;
use crate::semantic::library::Library;
use crate::testing::utils::{
    TEST_SLOTS, analyze_str, analyze_with_library, jit_engine, register_str, slots_returned_by,
    snapshot_codegen_context, string_bytes,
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
///
/// # Safety
///
/// `out` must point to an outcome buffer, as it does when compiled code calls this.
unsafe extern "C" fn mock_create(out: *mut usize, low: i64, _elem_size: i64) -> u32 {
    let handle = STAMPS.with_borrow_mut(|stamps| {
        stamps.push(low);
        stamps.len()
    });
    unsafe { out.write(handle) };
    0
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
/// slot `index` of its outcome buffer to `check`, along with the low bounds that `stamp` was
/// called with. `check` runs while the JIT is alive, so it can read through pointers.
fn with_result(
    src: &str,
    callee: &str,
    args: &[i64],
    index: usize,
    check: impl FnOnce(u64, &[i64]),
) {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(
        &format!("{STAMP}\n{src}"),
        CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target()),
    );
    let engine = jit_engine(&codegen_ctx.module);
    if let Some(create) = codegen_ctx.module.get_function("CLU_RT_array_create") {
        engine.add_global_mapping(&create, mock_create as *const () as usize);
    }
    STAMPS.with_borrow_mut(Vec::clear);
    let symbol = proc_symbol(callee);
    // SAFETY: each callee in this file takes the given number of CLU ints, and has no more
    // results than the buffer has slots.
    let slots: [u64; TEST_SLOTS] = unsafe {
        match *args {
            [] => {
                let f = engine
                    .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&symbol)
                    .unwrap();
                slots_returned_by(|out| f.call(out))
            }
            [a] => {
                let f = engine
                    .get_function::<unsafe extern "C" fn(*mut u64, i64) -> u32>(&symbol)
                    .unwrap();
                slots_returned_by(|out| f.call(out, a))
            }
            [a, b] => {
                let f = engine
                    .get_function::<unsafe extern "C" fn(*mut u64, i64, i64) -> u32>(&symbol)
                    .unwrap();
                slots_returned_by(|out| f.call(out, a, b))
            }
            _ => panic!("with_result takes at most two arguments"),
        }
    };
    STAMPS.with_borrow(|stamps| check(slots[index], stamps));
}

/// Like `with_result`, for tests that only need the result's bits.
fn result_of(src: &str, callee: &str, args: &[i64], index: usize) -> u64 {
    let mut out = None;
    with_result(src, callee, args, index, |result, _| out = Some(result));
    out.expect("check should run")
}

const DIVMOD: &str = "divmod = proc (a, b: int) returns (int, int)
                          return (a / b, a // b)
                      end divmod";

#[test]
fn ir_stores_each_result_in_its_own_slot() {
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(DIVMOD, snapshot_codegen_context(&llvm_ctx, "clu_module"));

    insta::assert_snapshot!(codegen_ctx.get_ir(), @r###"
    ; ModuleID = 'clu_module'
    source_filename = "clu_module"
    target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
    target triple = "x86_64-unknown-linux-gnu"

    @str.0 = private unnamed_addr constant { i64, [32 x i8] } { i64 32, [32 x i8] c"unhandled exception: zero_divide" }, align 8
    @str.1 = private unnamed_addr constant { i64, [29 x i8] } { i64 29, [29 x i8] c"unhandled exception: overflow" }, align 8
    @str.2 = private unnamed_addr constant { i64, [32 x i8] } { i64 32, [32 x i8] c"unhandled exception: zero_divide" }, align 8
    @"CLU_v1_proc_divmod$22dc2369600fe417.value" = constant { ptr, ptr } { ptr @"CLU_v1_proc_divmod$22dc2369600fe417.word", ptr null }
    @CLU_v1_def_divmod = constant i8 0

    define i32 @"CLU_v1_proc_divmod$22dc2369600fe417"(ptr %out, i64 %a, i64 %b) {
    entry:
      %a1 = alloca i64, align 8
      store i64 %a, ptr %a1, align 8
      %b2 = alloca i64, align 8
      store i64 %b, ptr %b2, align 8
      %a3 = load i64, ptr %a1, align 8
      %b4 = load i64, ptr %b2, align 8
      %div.is_zero = icmp eq i64 %b4, 0
      br i1 %div.is_zero, label %div.zero_divide, label %div.zero_divide.ok

    div.zero_divide:                                  ; preds = %entry
      store ptr @str.0, ptr %out, align 8
      ret i32 1

    div.zero_divide.ok:                               ; preds = %entry
      %div.is_min = icmp eq i64 %a3, -9223372036854775808
      %div.by_minus_one = icmp eq i64 %b4, -1
      %div.overflows = and i1 %div.is_min, %div.by_minus_one
      br i1 %div.overflows, label %div.overflow, label %div.overflow.ok

    div.overflow:                                     ; preds = %div.zero_divide.ok
      store ptr @str.1, ptr %out, align 8
      ret i32 1

    div.overflow.ok:                                  ; preds = %div.zero_divide.ok
      %div.sdiv = sdiv i64 %a3, %b4
      %div.srem = srem i64 %a3, %b4
      %div.needs_step = icmp slt i64 %div.srem, 0
      %div.divisor_is_negative = icmp slt i64 %b4, 0
      %div.step = select i1 %div.divisor_is_negative, i64 1, i64 -1
      %div.adjusted = add i64 %div.sdiv, %div.step
      %div = select i1 %div.needs_step, i64 %div.adjusted, i64 %div.sdiv
      %a5 = load i64, ptr %a1, align 8
      %b6 = load i64, ptr %b2, align 8
      %mod.is_zero = icmp eq i64 %b6, 0
      br i1 %mod.is_zero, label %mod.zero_divide, label %mod.zero_divide.ok

    mod.zero_divide:                                  ; preds = %div.overflow.ok
      store ptr @str.2, ptr %out, align 8
      ret i32 1

    mod.zero_divide.ok:                               ; preds = %div.overflow.ok
      %mod.by_minus_one = icmp eq i64 %b6, -1
      %mod.divisor = select i1 %mod.by_minus_one, i64 1, i64 %b6
      %mod.srem = srem i64 %a5, %mod.divisor
      %mod.plus = add i64 %mod.srem, %mod.divisor
      %mod.minus = sub i64 %mod.srem, %mod.divisor
      %mod.divisor_is_negative = icmp slt i64 %mod.divisor, 0
      %mod.adjusted = select i1 %mod.divisor_is_negative, i64 %mod.minus, i64 %mod.plus
      %mod.srem_is_negative = icmp slt i64 %mod.srem, 0
      %mod = select i1 %mod.srem_is_negative, i64 %mod.adjusted, i64 %mod.srem
      store i64 %div, ptr %out, align 8
      %slot = getelementptr inbounds i64, ptr %out, i64 1
      store i64 %mod, ptr %slot, align 8
      ret i32 0
    }

    define private i32 @"CLU_v1_proc_divmod$22dc2369600fe417.word"(ptr %out, ptr %inst, i64 %word, i64 %word1) {
    entry:
      %status = call i32 @"CLU_v1_proc_divmod$22dc2369600fe417"(ptr %out, i64 %word, i64 %word1)
      ret i32 %status
    }
    "###);
}

#[test]
fn external_multi_result_procs_take_an_outcome_buffer() {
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

    insta::assert_snapshot!(codegen_ctx.get_ir(), @r###"
    ; ModuleID = 'clu_module'
    source_filename = "clu_module"
    target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
    target triple = "x86_64-unknown-linux-gnu"

    @"CLU_v1_proc_start_up$e90f8a0845e1bbf4.value" = constant { ptr, ptr } { ptr @"CLU_v1_proc_start_up$e90f8a0845e1bbf4.word", ptr null }
    @CLU_v1_def_start_up = constant i8 0
    @CLU_v1_references = internal constant [1 x ptr] [ptr @"CLU_v1_proc_pair$9ba4290c2329232a"]
    @llvm.used = appending global [1 x ptr] [ptr @CLU_v1_references], section "llvm.metadata"

    declare i32 @"CLU_v1_proc_pair$9ba4290c2329232a"(ptr)

    define i32 @"CLU_v1_proc_start_up$e90f8a0845e1bbf4"(ptr %out) {
    entry:
      %buffer = alloca [2 x i64], align 8
      %status = call i32 @"CLU_v1_proc_pair$9ba4290c2329232a"(ptr %buffer)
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
      store i64 0, ptr %out, align 8
      ret i32 0
    }

    declare void @CLU_RT_bad_status(i32)

    define private i32 @"CLU_v1_proc_start_up$e90f8a0845e1bbf4.word"(ptr %out, ptr %inst) {
    entry:
      %status = call i32 @"CLU_v1_proc_start_up$e90f8a0845e1bbf4"(ptr %out)
      ret i32 %status
    }
    "###);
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
        assert_eq!(result_of(src, "nine", &[100], index), 100 + index as u64);
    }
}

#[test]
fn pointer_null_and_edge_results_keep_their_values() {
    let src = r#"misc = proc () returns (null, string, char, int, array[int])
                     return (nil, "hi", '\377', -5, stamp(7))
                 end misc"#;
    with_result(src, "misc", &[], 1, |result, _| {
        // SAFETY: the JIT is alive, and the result is the address of a string literal.
        assert_eq!(unsafe { string_bytes(result) }, b"hi");
    });
    assert_eq!(result_of(src, "misc", &[], 2), 0o377);
    assert_eq!(result_of(src, "misc", &[], 3), (-5i64) as u64);
    with_result(src, "misc", &[], 4, |result, stamps| {
        assert_eq!(stamps, [7]);
        assert_eq!(result, 1);
    });
}

#[test]
fn a_failing_result_leaves_the_earlier_results_unwritten() {
    const UNWRITTEN: u64 = 0xdead_beef_dead_beef;
    let llvm_ctx = Context::create();
    let codegen_ctx = compile(
        "missing = proc () returns (int)
         end missing

         three = proc () returns (int, int, int)
             return (1, 2, missing())
         end three",
        CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target()),
    );
    let engine = jit_engine(&codegen_ctx.module);
    let mut slots = [UNWRITTEN; TEST_SLOTS];
    // SAFETY: three takes no arguments and has three results.
    let status = unsafe {
        engine
            .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol("three"))
            .unwrap()
            .call(slots.as_mut_ptr())
    };
    assert_eq!(status, 1, "the failure should reach three's caller");
    // SAFETY: the JIT is alive, and slot 0 holds the address of the failure message.
    assert_eq!(unsafe { string_bytes(slots[0]) }, b"no return values");
    assert_eq!(slots[1..3], [UNWRITTEN, UNWRITTEN]);
}

#[test]
fn a_conflicting_declaration_is_rejected_without_changing_the_signature() {
    let mut lib = Library::new();
    register_str(
        &mut lib,
        "pair.clu",
        "pair = proc () returns (int, int)
             return (1, 2)
         end pair",
    )
    .expect("pair should register");
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    let (pair, _) = analyze_str(
        "pair = proc () returns (int, int)
             return (1, 2)
         end pair",
    );
    pair.unwrap()
        .codegen(&codegen_ctx)
        .expect("pair should compile");

    let mut conflicting = analyze_with_library(
        "start_up = proc () returns (int)
             pair()
             return (0)
         end start_up",
        "start_up.clu",
        &mut lib,
    )
    .expect("start_up should analyze");
    conflicting.external_prototypes[0].signature.outputs =
        crate::semantic::analyzer::Outputs::Returns(vec![]);
    assert_eq!(
        conflicting.codegen(&codegen_ctx).unwrap_err(),
        crate::codegen::CodeGenError::SymbolAlreadyDefined("pair".to_owned())
    );
    assert_eq!(
        codegen_ctx
            .recorded_signature("pair")
            .map(|signature| signature.results),
        Some(vec![crate::semantic::sem_tree::TypeSpec::Int; 2])
    );
}

#[test]
fn a_procedure_is_not_emitted_into_a_declaration_with_another_signature() {
    let (module, _) = analyze_str(
        "pair = proc () returns (int, int)
             return (1, 2)
         end pair",
    );
    let module = module.expect("pair should analyze");
    let pair = module.components[0]
        .procedures()
        .next()
        .expect("pair should be a procedure");
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    let mut single = pair.clone();
    single.returns.pop();
    single.codegen(&codegen_ctx).expect("single should compile");

    assert_eq!(
        pair.codegen(&codegen_ctx).unwrap_err(),
        crate::codegen::CodeGenError::SymbolAlreadyDefined("pair".to_owned())
    );
}
