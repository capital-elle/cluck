//! Run routines with own variables several times, since the IR snapshots can't show what a later
//! call sees.
//!
//! Each test starts a new JIT, so its own variables start out uninitialized.

use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;

use super::{proc_symbol, CodeGen, CodeGenContext};
use crate::back_end::setup_target;
use crate::testing::utils::{analyze_str, jit_engine, proc0, proc1, string_bytes, TEST_SLOTS};

/// Compile `src`, JIT it, and hand the engine to `run`.
fn with_engine(src: &str, run: impl FnOnce(&ExecutionEngine)) {
    let llvm_ctx = Context::create();
    let codegen_ctx = CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target());
    let (module, _) = analyze_str(src);
    module
        .expect("source should analyze")
        .codegen(&codegen_ctx)
        .expect("source should compile");
    codegen_ctx
        .module
        .verify()
        .expect("generated module should verify");
    run(&jit_engine(&codegen_ctx.module));
}

#[test]
fn own_variables_keep_their_values_and_initialize_once() {
    let src = "\
divmod = proc (a: int, b: int) returns (int, int)
    return (a / b, a // b)
end divmod

counter = proc (step: int) returns (int)
    own n: int := step
    own calls: int := 0
    own q, r: int := divmod(n, 3)
    calls := calls + 1
    n := n + step
    return (n * 1000 + calls * 100 + q * 10 + r)
end counter";
    with_engine(src, |engine| {
        // SAFETY: counter takes one CLU int (i64) and returns one.
        let counter = unsafe { proc1::<i64>(engine, "counter") };
        // The first call initializes n to 5, and q, r to divmod(5, 3). Later calls with a
        // different step don't initialize them again.
        assert_eq!(counter(5), 10_112);
        assert_eq!(counter(1), 11_212);
        assert_eq!(counter(2), 13_312);
    });
}

#[test]
fn recursive_calls_share_own_variables() {
    let src = "\
depth = proc (k: int) returns (int)
    own calls: int := 0
    calls := calls + 1
    if k > 0 then
        depth(k - 1)
    end
    return (calls)
end depth";
    with_engine(src, |engine| {
        // SAFETY: depth takes one CLU int (i64) and returns one.
        let depth = unsafe { proc1::<i64>(engine, "depth") };
        assert_eq!(depth(3), 4);
        assert_eq!(depth(0), 5);
    });
}

#[test]
fn a_call_during_initialization_skips_the_initializers() {
    // Like the own_init pattern in §13.5, setup runs inside p's initialization and calls p. If
    // the inner call started the initialization again, it would recurse forever. setup's result
    // grows each time it runs, so a second run would change p's result.
    let src = "\
p = proc (inner: bool) returns (int)
    own x: int := setup()
    own y: int := x + 1
    if inner then
        return (0)
    end
    return (x * 10 + y)
end p

setup = proc () returns (int)
    own calls: int := 0
    calls := calls + 1
    return (p(true) + 4 + calls)
end setup";
    with_engine(src, |engine| {
        // SAFETY: p takes one CLU bool (i1, passed as a byte) and returns one int.
        let p = unsafe { proc1::<bool>(engine, "p") };
        assert_eq!(p(false), 56);
        assert_eq!(p(false), 56);
    });
}

#[test]
fn a_failed_initialization_is_not_retried() {
    // fails_first signals failure on its first call only.
    let src = "\
fails_first = proc () returns (int)
    own calls: int := 0
    calls := calls + 1
    if calls > 1 then
        return (calls)
    end
end fails_first

p = proc () returns (int)
    own a: int := 7
    own b: int := fails_first()
    return (a)
end p";
    with_engine(src, |engine| {
        // SAFETY: p takes no arguments and returns one int, so its buffer needs one slot.
        let p = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol("p"))
                .expect("p should be defined")
        };
        let mut slots = [0; TEST_SLOTS];
        assert_eq!(unsafe { p.call(slots.as_mut_ptr()) }, 1, "p should fail");
        // SAFETY: a failure leaves its message, a string literal in the JIT, in slot 0.
        assert_eq!(unsafe { string_bytes(slots[0]) }, b"no return values");

        // The second call keeps a's value and doesn't call fails_first again, so the next call
        // to fails_first is its second.
        assert_eq!(unsafe { p.call(slots.as_mut_ptr()) }, 0, "p should return");
        assert_eq!(slots[0], 7);
        // SAFETY: fails_first takes no arguments and returns one int.
        assert_eq!(unsafe { proc0(engine, "fails_first")() }, 2);
    });
}
