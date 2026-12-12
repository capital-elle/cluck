//! Exercise compiled iterators and their body callbacks.

use std::ptr;

use inkwell::context::Context;

use super::{iter_symbol, CodeGen, CodeGenError};
use crate::semantic::sem_tree::TopLevelItem;
use crate::testing::utils::{
    analyze_str, call_with_slots, snapshot_codegen_context, string_bytes, with_jit,
};

#[test]
fn iterator_finishes_or_signals_with_its_formals_after_body_and_env() {
    let src = "\
count = iter (from, to: int) yields (int) signals (bad_range(int))
    if from > to then
        signal bad_range(from)
    end
    i: int := from
    while i <= to do
        if i = 0 then
            return
        end
        i := i + 1
    end
end count";

    with_jit(src, |engine| {
        // SAFETY: `count` takes `%out`, the body function, its environment and two `int`s, and
        // writes at most one slot. It has no `yield`, so it never calls the body function.
        let count = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64, *const u8, *const u8, i64, i64) -> u32>(
                    &iter_symbol("count"),
                )
                .expect("count should exist")
        };
        let run = |from, to| {
            // SAFETY: `call_with_slots` passes a buffer of `TEST_SLOTS` slots.
            call_with_slots(|out| unsafe { count.call(out, ptr::null(), ptr::null(), from, to) })
        };

        assert_eq!(run(1, 3).0, 0, "reaching the end finishes the iterator");
        assert_eq!(run(-2, 3).0, 0, "return finishes the iterator");
        let (status, slots) = run(7, 3);
        assert_eq!((status, slots[0]), (2, 7), "bad_range(7)");
    });
}

#[test]
fn an_iterator_is_emitted_only_once() {
    let src = "\
count = iter () signals (done)
end count";
    let (module, _) = analyze_str(src);
    let module = module.expect("count should analyze");
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    module.codegen(&codegen_ctx).expect("count should compile");
    let TopLevelItem::Iterator(count) = &module.components[0] else {
        panic!("count should be an iterator");
    };
    let mut changed = count.clone();
    changed.signals.clear();

    assert_eq!(
        changed.codegen(&codegen_ctx).unwrap_err(),
        CodeGenError::SymbolAlreadyDefined("count".to_owned())
    );
}

struct YieldEnv {
    items: Vec<i64>,
    stop_after: Option<usize>,
}

unsafe extern "C" fn record_int(env: *mut YieldEnv, values: *const u64) -> u32 {
    // SAFETY: tests pass a valid `&mut YieldEnv` as `%env` and at least 1 slot as `%values`.
    let env = unsafe { &mut *env };
    let val = unsafe { values.read() as i64 };
    env.items.push(val);
    if env.stop_after == Some(env.items.len()) {
        1
    } else {
        0
    }
}

unsafe extern "C" fn count_empty(env: *mut usize, _values: *const u64) -> u32 {
    // SAFETY: tests pass a valid `&mut usize` as `%env`.
    let count = unsafe { &mut *env };
    *count += 1;
    0
}

#[test]
fn yield_delivers_values_in_order_and_stops_immediately() {
    let src = "\
count = iter (from, to: int) yields (int)
    i: int := from
    while i <= to do
        yield (i)
        i := i + 1
    end
end count

stop_check = iter () yields (int)
    yield (1)
        except others:
            yield (99)
        end
    yield (2)
end stop_check";

    with_jit(src, |engine| {
        // SAFETY: `count` takes `%out`, `%body`, `%env`, and two `int`s.
        let count = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(
                    *mut u64,
                    unsafe extern "C" fn(*mut YieldEnv, *const u64) -> u32,
                    *mut YieldEnv,
                    i64,
                    i64,
                ) -> u32>(&iter_symbol("count"))
                .expect("count should exist")
        };
        let mut env = YieldEnv {
            items: vec![],
            stop_after: None,
        };
        let (status, _) =
            call_with_slots(|out| unsafe { count.call(out, record_int, &raw mut env, 1, 4) });
        assert_eq!(status, 0);
        assert_eq!(env.items, [1, 2, 3, 4]);

        // SAFETY: `stop_check` takes `%out`, `%body`, `%env`.
        let stop_check = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(
                    *mut u64,
                    unsafe extern "C" fn(*mut YieldEnv, *const u64) -> u32,
                    *mut YieldEnv,
                ) -> u32>(&iter_symbol("stop_check"))
                .expect("stop_check should exist")
        };
        let mut stop_env = YieldEnv {
            items: vec![],
            stop_after: Some(1),
        };
        let (status, _) =
            call_with_slots(|out| unsafe { stop_check.call(out, record_int, &raw mut stop_env) });
        assert_eq!(status, 0);
        assert_eq!(stop_env.items, [1]);
    });
}

#[test]
fn zero_value_yield_calls_body_once_per_yield() {
    let src = "\
twice = iter ()
    yield
    yield
end twice";

    with_jit(src, |engine| {
        // SAFETY: `twice` takes `%out`, `%body`, `%env`.
        let twice = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(
                    *mut u64,
                    unsafe extern "C" fn(*mut usize, *const u64) -> u32,
                    *mut usize,
                ) -> u32>(&iter_symbol("twice"))
                .expect("twice should exist")
        };
        let mut calls = 0usize;
        let (status, _) =
            call_with_slots(|out| unsafe { twice.call(out, count_empty, &raw mut calls) });
        assert_eq!(status, 0);
        assert_eq!(calls, 2);
    });
}

#[test]
fn yield_expression_exception_runs_before_body_and_can_be_caught_or_fail() {
    let src = "\
uncaught = iter (x: int) yields (int)
    yield (x + 1)
end uncaught

caught = iter (x: int) yields (int)
    yield (x + 1)
        except when overflow:
            yield (42)
        end
end caught";

    with_jit(src, |engine| {
        type IterFn = unsafe extern "C" fn(
            *mut u64,
            unsafe extern "C" fn(*mut YieldEnv, *const u64) -> u32,
            *mut YieldEnv,
            i64,
        ) -> u32;
        // SAFETY: `uncaught` and `caught` take `%out`, `%body`, `%env`, and one `int`.
        let uncaught = unsafe {
            engine
                .get_function::<IterFn>(&iter_symbol("uncaught"))
                .expect("uncaught should exist")
        };
        let caught = unsafe {
            engine
                .get_function::<IterFn>(&iter_symbol("caught"))
                .expect("caught should exist")
        };

        let mut env = YieldEnv {
            items: vec![],
            stop_after: None,
        };
        let (status, slots) = call_with_slots(|out| unsafe {
            uncaught.call(out, record_int, &raw mut env, i64::MAX)
        });
        assert_eq!(status, 1);
        assert!(
            env.items.is_empty(),
            "body must not run when yield overflows"
        );
        // SAFETY: status 1 stores a live string literal in slot 0 while the JIT lives.
        assert_eq!(
            unsafe { string_bytes(slots[0]) },
            b"unhandled exception: overflow"
        );

        let mut caught_env = YieldEnv {
            items: vec![],
            stop_after: None,
        };
        let (status, _) = call_with_slots(|out| unsafe {
            caught.call(out, record_int, &raw mut caught_env, i64::MAX)
        });
        assert_eq!(status, 0);
        assert_eq!(caught_env.items, [42]);
    });
}

unsafe extern "C" fn record_two(env: *mut Vec<i64>, values: *const u64) -> u32 {
    // SAFETY: the test passes a valid `&mut Vec<i64>` as `%env` and two slots as `%values`.
    let (items, values) = unsafe { (&mut *env, std::slice::from_raw_parts(values, 2)) };
    items.extend(values.iter().map(|&slot| slot as i64));
    0
}

#[test]
fn yield_stores_its_values_after_evaluating_them_all() {
    let src = "\
step = proc () returns (int)
    own n: int := 0
    n := n + 1
    return (n)
end step

steps = iter () yields (int, int)
    yield (step(), step())
end steps";

    with_jit(src, |engine| {
        // SAFETY: `steps` takes `%out`, `%body` and `%env`, and yields two `int`s.
        let steps = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(
                    *mut u64,
                    unsafe extern "C" fn(*mut Vec<i64>, *const u64) -> u32,
                    *mut Vec<i64>,
                ) -> u32>(&iter_symbol("steps"))
                .expect("steps should exist")
        };
        let mut items = vec![];
        // SAFETY: `call_with_slots` passes a buffer of `TEST_SLOTS` slots.
        let (status, _) =
            call_with_slots(|out| unsafe { steps.call(out, record_two, &raw mut items) });
        assert_eq!(status, 0);
        // The second call to `step` reuses the outcome buffer, so storing the first value
        // before making it would lose that value.
        assert_eq!(items, [1, 2]);
    });
}

#[test]
fn unsupported_transfers_cannot_return_a_callback_status_by_mistake() {
    for (kind, statement) in [
        ("proc", "for in once() do return end"),
        ("proc", "for in once() do signal failure(\"stop\") end"),
        ("iter", "for in once() do yield end"),
        ("proc", "for in once() do exit done end except when done: end"),
        ("proc", "for in once() do for in once() do i: int := 1 / 0 end end except when zero_divide: end"),
    ] {
        let src = format!("once = iter () yield end once\nrun = {kind} () {statement} end run");
        let (module, _) = analyze_str(&src);
        let llvm = Context::create();
        let context = snapshot_codegen_context(&llvm, "clu_module");
        let error = module.unwrap().codegen(&context).unwrap_err();
        assert!(matches!(error, CodeGenError::BuildFailed(ref message) if message.contains("not supported yet")), "{statement}: {error}");
    }
}

#[test]
fn failed_for_body_restores_the_caller_for_a_later_loop() {
    let (module, _) = analyze_str(
        "once = iter () yields (int) yield (1) end once
         run = proc ()
            for i: int in once() do return end
            for i: int in once() do break end
         end run",
    );
    let module = module.unwrap();
    let [TopLevelItem::Iterator(once), TopLevelItem::Procedure(run)] = module.components.as_slice()
    else {
        panic!("expected once and run");
    };
    let llvm = Context::create();
    let context = snapshot_codegen_context(&llvm, "clu_module");
    once.codegen(&context).unwrap();
    let ty = super::outcome::routine_type(&[], &context);
    context
        .emit_nested_function("caller", ty, vec![], 1, |_| {
            let entry = context.current_block()?;
            let scratch = context.outcome_buffer()?;
            let statements = &run.body.statements;
            assert!(statements[0].codegen(&context).is_err());
            assert_eq!(context.current_block()?, entry);
            assert_eq!(context.outcome_buffer()?, scratch);
            assert!(context.get_symbol("i").is_none());
            assert!(context.innermost_loop().is_none());
            statements[1].codegen(&context)?;
            super::outcome::return_status(0, &context)
        })
        .unwrap();
    context.module.verify().unwrap();
}
