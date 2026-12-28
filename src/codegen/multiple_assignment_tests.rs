//! Validate code generation and execution of multiple assignments.
//!
//! `stamp(n)` records each call's argument in execution order through a mocked runtime call, so
//! tests can check evaluation order and count alongside the assigned values.

use std::cell::RefCell;

use inkwell::context::Context;

use super::{CodeGen, CodeGenContext, proc_symbol};
use crate::back_end::setup_target;
use crate::testing::utils::{TEST_SLOTS, analyze_str, jit_engine, slots_returned_by, string_bytes};

const STAMP: &str = "stamp = proc (n: int) returns (array[int])
                         return (array[int]$[n:])
                     end stamp";

const DIVMOD: &str = "divmod = proc (a, b: int) returns (int, int)
                          return (a / b, a // b)
                      end divmod";

thread_local! {
    static STAMPS: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
}

/// Mock `CLU_RT_array_create`. Returns sequential 1-based handles that are never dereferenced.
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

fn run_with_stamps(
    src: &str,
    callee: &str,
    args: &[i64],
    check: impl FnOnce(u32, &[u64; TEST_SLOTS], &[i64]),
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
    let mut slots = [0u64; TEST_SLOTS];
    // SAFETY: each callee in this file takes at most 3 CLU ints and writes within `slots`.
    let status = unsafe {
        match *args {
            [] => engine
                .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&symbol)
                .unwrap()
                .call(slots.as_mut_ptr()),
            [a] => engine
                .get_function::<unsafe extern "C" fn(*mut u64, i64) -> u32>(&symbol)
                .unwrap()
                .call(slots.as_mut_ptr(), a),
            [a, b] => engine
                .get_function::<unsafe extern "C" fn(*mut u64, i64, i64) -> u32>(&symbol)
                .unwrap()
                .call(slots.as_mut_ptr(), a, b),
            [a, b, c] => engine
                .get_function::<unsafe extern "C" fn(*mut u64, i64, i64, i64) -> u32>(&symbol)
                .unwrap()
                .call(slots.as_mut_ptr(), a, b, c),
            _ => panic!("run_with_stamps takes at most three arguments"),
        }
    };
    STAMPS.with_borrow(|stamps| check(status, &slots, stamps));
}

/// Like `run_with_stamps`, for tests that only need a normal return's slots.
fn slots_of(src: &str, callee: &str, args: &[i64]) -> [u64; TEST_SLOTS] {
    let mut out = None;
    run_with_stamps(src, callee, args, |status, slots, _| {
        assert_eq!(status, 0);
        out = Some(*slots);
    });
    out.expect("check should run")
}

#[test]
fn swap_and_three_way_rotate_update_all_targets_from_old_values() {
    let src = "swap = proc (a, b: int) returns (int, int)
                   a, b := b, a
                   return (a, b)
               end swap

               rotate = proc (i, j, k: int) returns (int, int, int)
                   i, j, k := j, k, i
                   return (i, j, k)
               end rotate";
    let swapped = slots_of(src, "swap", &[10, 20]);
    assert_eq!(swapped[..2], [20, 10]);

    let rotated = slots_of(src, "rotate", &[1, 2, 3]);
    assert_eq!(rotated[..3], [2, 3, 1]);
}

#[test]
fn rhs_reads_assigned_target_before_stores() {
    let src = "step = proc (x, y: int) returns (int, int)
                   x, y := y + 1, x
                   return (x, y)
               end step

               fib = proc (n: int) returns (int, int)
                   a, b: int
                   a, b := 0, 1
                   i: int := 0
                   while i < n do
                       a, b := b, a + b
                       i := i + 1
                   end
                   return (a, b)
               end fib";
    let stepped = slots_of(src, "step", &[10, 20]);
    assert_eq!(stepped[..2], [21, 10]);

    run_with_stamps(src, "fib", &[6], |status, slots, _| {
        assert_eq!(status, 0);
        assert_eq!(slots[..2], [8, 13]);
    });
}

#[test]
fn list_items_are_evaluated_once_from_left_to_right() {
    let src = "assign_stamps = proc () returns (array[int], array[int])
                   a, b: array[int]
                   a, b := stamp(1), stamp(2)
                   a, b := b, a
                   return (a, b)
               end assign_stamps";
    run_with_stamps(src, "assign_stamps", &[], |status, slots, stamps| {
        assert_eq!(status, 0);
        assert_eq!(stamps, [1, 2]);
        assert_eq!(slots[..2], [2, 1]);
    });
}

#[test]
fn call_form_lands_heterogeneous_results_in_matching_targets() {
    let src = r#"unpack = proc (flag: bool) returns (int, bool, char, real, string, array[int])
                     return (-5, flag, '\377', 2.5, "ok", stamp(42))
                 end unpack

                 assign_all = proc (initial: bool, next: bool) returns (int, bool, char, real, string, array[int])
                     i: int := 0
                     b: bool := initial
                     c: char := 'a'
                     r: real := 0.0
                     s: string := ""
                     a: array[int] := stamp(0)
                     i, b, c, r, s, a := unpack(next)
                     return (i, b, c, r, s, a)
                 end assign_all"#;

    let llvm_ctx = Context::create();
    let codegen_ctx = compile(
        &format!("{STAMP}\n{src}"),
        CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target()),
    );
    let engine = jit_engine(&codegen_ctx.module);
    let create = codegen_ctx
        .module
        .get_function("CLU_RT_array_create")
        .unwrap();
    engine.add_global_mapping(&create, mock_create as *const () as usize);

    for (initial, next, expected_flag) in [(false, true, 1u64), (true, false, 0u64)] {
        STAMPS.with_borrow_mut(Vec::clear);
        let symbol = proc_symbol("assign_all");
        // SAFETY: `assign_all` takes two bools (`i8`/`bool` ABI as `bool`) and writes 6 slots.
        let slots = unsafe {
            let f = engine
                .get_function::<unsafe extern "C" fn(*mut u64, bool, bool) -> u32>(&symbol)
                .unwrap();
            slots_returned_by(|out| f.call(out, initial, next))
        };
        assert_eq!(slots[0], (-5i64) as u64);
        assert_eq!(slots[1], expected_flag);
        assert_eq!(slots[2], 0o377);
        assert_eq!(slots[3], 2.5f64.to_bits());
        // SAFETY: the JIT is alive, and slot 4 holds the address of `"ok"`.
        assert_eq!(unsafe { string_bytes(slots[4]) }, b"ok");
        assert_eq!(slots[5], 2);
        STAMPS.with_borrow(|stamps| assert_eq!(stamps, &[0, 42]));
    }
}

#[test]
fn call_form_evaluates_arguments_before_overwriting_targets() {
    let src = format!(
        "{DIVMOD}
         divide_in_place = proc (q, r: int) returns (int, int)
             q, r := divmod(q, r)
             return (q, r)
         end divide_in_place"
    );
    for ((a, b), (q, r)) in [
        ((17, 5), (3, 2)),
        ((-7, 2), (-4, 1)),
        ((7, -2), (-3, 1)),
        ((-7, -2), (4, 1)),
    ] {
        let slots = slots_of(&src, "divide_in_place", &[a, b]);
        assert_eq!(
            (slots[0] as i64, slots[1] as i64),
            (q, r),
            "divide_in_place({a}, {b})"
        );
    }
}

#[test]
fn failing_multi_assign_propagates_failure_before_later_code() {
    let src = "missing_one = proc () returns (int)
               end missing_one

               missing_two = proc () returns (int, int)
               end missing_two

               fail_list = proc () returns (array[int], int)
                   a: array[int] := stamp(0)
                   b: int := 1
                   a, b := stamp(1), missing_one()
                   stamp(99)
                   return (a, b)
               end fail_list

               fail_call = proc () returns (int, int)
                   a, b: int
                   a, b := 1, 2
                   a, b := missing_two()
                   stamp(99)
                   return (a, b)
               end fail_call";

    run_with_stamps(src, "fail_list", &[], |status, slots, stamps| {
        assert_eq!(status, 1);
        // SAFETY: the JIT is alive, and slot 0 holds the failure message.
        assert_eq!(unsafe { string_bytes(slots[0]) }, b"no return values");
        assert_eq!(stamps, [0, 1]);
    });

    run_with_stamps(src, "fail_call", &[], |status, slots, stamps| {
        assert_eq!(status, 1);
        // SAFETY: the JIT is alive, and slot 0 holds the failure message.
        assert_eq!(unsafe { string_bytes(slots[0]) }, b"no return values");
        assert!(stamps.is_empty());
    });
}
