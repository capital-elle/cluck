//! Run compiled iterators directly, before any `for` statement can, to check their statuses.

use std::ptr;

use inkwell::context::Context;

use super::{iter_symbol, CodeGen, CodeGenError};
use crate::semantic::sem_tree::TopLevelItem;
use crate::testing::utils::{analyze_str, call_with_slots, snapshot_codegen_context, with_jit};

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
