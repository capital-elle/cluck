//! Verify `signal` statements emit the expected status, slot values, evaluation order, and
//! caller outcome-buffer sizes.

use inkwell::context::Context;

use super::{proc_symbol, CodeGen, CodeGenError};
use crate::semantic::library::Library;
use crate::semantic::sem_tree::{
    Expression, Primary, Statement, TopLevelItem, TypeSpec, TypedExpression,
};
use crate::testing::utils::{
    analyze_str, analyze_with_library, register_str, snapshot_codegen_context, string_bytes,
    with_jit, TEST_SLOTS,
};

const UNWRITTEN: u64 = 0xdead_beef_dead_beef;

/// Extract a single LLVM function's `define` block from printed module IR.
fn function_ir<'a>(ir: &'a str, symbol: &str) -> &'a str {
    let header = format!("define i32 @\"{symbol}$");
    let start = ir
        .find(&header)
        .unwrap_or_else(|| panic!("missing definition for {symbol} in:\n{ir}"));
    let rest = &ir[start..];
    let end = rest.find("\n}").map_or(rest.len(), |idx| idx + 2);
    &rest[..end]
}

#[test]
fn signaller_returns_declared_status_and_values() {
    let src = "\
signaller = proc (i: int) returns (int) signals (zero, negative(int))
    if i < 0 then signal negative(-i)
    elseif i > 0 then return (i)
    elseif i = 0 then signal zero
    end
    signal failure(\"unreachable statement executed!\")
end signaller";

    let cases = [
        (-5_i64, 2_u32, Some(5_u64)),
        (0_i64, 3_u32, None),
        (7_i64, 0_u32, Some(7_u64)),
    ];

    with_jit(src, |engine| {
        // SAFETY: `signaller` takes one `int` (`i64`) after `%out` and writes at most 1 slot.
        let signaller = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64, i64) -> u32>(&proc_symbol(
                    "signaller",
                ))
                .expect("signaller should exist")
        };
        for (input, expected_status, expected_slot0) in cases {
            let mut slots = [UNWRITTEN; TEST_SLOTS];
            // SAFETY: `slots` has `TEST_SLOTS` 8-byte slots, sufficient for `signaller`.
            let status = unsafe { signaller.call(slots.as_mut_ptr(), input) };
            assert_eq!(status, expected_status, "input = {input}");
            if let Some(expected) = expected_slot0 {
                assert_eq!(slots[0], expected, "input = {input}");
            }
        }
    });
}

#[test]
fn signal_orders_statuses_by_name_and_stores_bool_in_low_byte() {
    let src = "\
p = proc (b: bool, n: int) signals (zz, pair(bool, int))
    signal pair(b, n + 1)
end p";

    with_jit(src, |engine| {
        // SAFETY: `p` takes `(bool, int)` after `%out` and writes 2 slots for `pair`.
        let proc_p = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64, bool, i64) -> u32>(&proc_symbol("p"))
                .expect("p should exist")
        };
        for (b, n, expected_byte, expected_int) in
            [(true, 41_i64, 1_u8, 42_i64), (false, -2, 0, -1)]
        {
            let mut slots = [UNWRITTEN; TEST_SLOTS];
            // SAFETY: `slots` has `TEST_SLOTS` 8-byte slots, sufficient for `p`.
            let status = unsafe { proc_p.call(slots.as_mut_ptr(), b, n) };
            assert_eq!(status, 2, "pair precedes zz alphabetically");
            assert_eq!(slots[0].to_ne_bytes()[0], expected_byte, "b = {b}");
            assert_eq!(slots[1], expected_int as u64, "n = {n}");
        }
    });
}

#[test]
fn signal_failure_returns_status_one_with_message() {
    let src = "\
fail_now = proc ()
    signal failure(\"boom\")
end fail_now";

    with_jit(src, |engine| {
        // SAFETY: `fail_now` takes no arguments after `%out` and writes 1 slot on failure.
        let fail_now = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol("fail_now"))
                .expect("fail_now should exist")
        };
        let mut slots = [UNWRITTEN; TEST_SLOTS];
        // SAFETY: `slots` has `TEST_SLOTS` 8-byte slots.
        let status = unsafe { fail_now.call(slots.as_mut_ptr()) };
        assert_eq!(status, 1);
        // SAFETY: the JIT is alive and slot 0 holds the failure message string.
        assert_eq!(unsafe { string_bytes(slots[0]) }, b"boom");
    });
}

#[test]
fn signal_evaluates_all_values_before_storing_any_slot() {
    let src = "\
missing = proc () returns (int)
end missing

fail_signal = proc () signals (triple(int, int, int))
    signal triple(1, 2, missing())
end fail_signal";

    with_jit(src, |engine| {
        // SAFETY: `fail_signal` takes no arguments after `%out`.
        let fail_signal = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol("fail_signal"))
                .expect("fail_signal should exist")
        };
        let mut slots = [UNWRITTEN; TEST_SLOTS];
        // SAFETY: `slots` has `TEST_SLOTS` 8-byte slots.
        let status = unsafe { fail_signal.call(slots.as_mut_ptr()) };
        assert_eq!(status, 1);
        // SAFETY: the JIT is alive and slot 0 holds the failure message string.
        assert_eq!(unsafe { string_bytes(slots[0]) }, b"no return values");
        assert_eq!(slots[1..3], [UNWRITTEN, UNWRITTEN]);
    });
}

#[test]
fn caller_buffer_covers_same_module_signal_values() {
    let src = "\
two = proc () signals (pair(int, int))
end two

c = proc ()
    two()
end c";

    let (module, _) = analyze_str(src);
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    module
        .expect("source should analyze")
        .codegen(&codegen_ctx)
        .expect("source should compile");
    codegen_ctx
        .module
        .verify()
        .expect("generated module should verify");

    let ir = codegen_ctx.module.print_to_string().to_string();
    let caller_ir = function_ir(&ir, &proc_symbol("c"));
    assert!(
        caller_ir.contains("alloca [2 x i64]"),
        "expected 2-slot buffer in c:\n{caller_ir}"
    );
}

#[test]
fn caller_buffer_covers_external_signal_values() {
    let mut lib = Library::new();
    register_str(
        &mut lib,
        "ext.clu",
        "\
ext = proc () returns (int) signals (zero, pair(int, int))
    return (0)
end ext",
    )
    .expect("ext should register");

    let module = analyze_with_library(
        "\
caller = proc ()
    x: int := ext()
end caller",
        "caller.clu",
        &mut lib,
    )
    .expect("caller should analyze");

    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    module.codegen(&codegen_ctx).expect("caller should compile");
    codegen_ctx
        .module
        .verify()
        .expect("generated module should verify");

    let ir = codegen_ctx.module.print_to_string().to_string();
    let caller_ir = function_ir(&ir, &proc_symbol("caller"));
    assert!(
        caller_ir.contains("alloca [2 x i64]"),
        "expected 2-slot buffer in caller:\n{caller_ir}"
    );
    // The caller's switch handles the external callee's signals, not just failure.
    assert!(
        caller_ir.contains("label %call.unhandled.pair"),
        "{caller_ir}"
    );
    assert!(
        caller_ir.contains("label %call.unhandled.zero"),
        "{caller_ir}"
    );
}

#[test]
fn a_signal_value_of_the_wrong_type_is_rejected() {
    let (module, _) = analyze_str("p = proc ()\n    signal failure(\"x\")\nend p");
    let mut module = module.expect("source should analyze");
    let TopLevelItem::Procedure(procedure) = &mut module.components[0] else {
        panic!("the first item should be a procedure");
    };
    let Statement::Signal { values, .. } = &mut procedure.body.statements[0] else {
        panic!("p should start with its signal");
    };
    values[0] = TypedExpression {
        typ: TypeSpec::Int,
        exp: Expression::Primary(Primary::IntLiteral(1)),
    };

    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    assert_eq!(
        module.codegen(&codegen_ctx).unwrap_err(),
        CodeGenError::BuildFailed(
            "signal 'failure' values don't match its declared types".to_owned()
        )
    );
}

#[test]
fn the_implicit_handler_turns_declared_signals_into_failure() {
    let src = "\
signaller = proc (i: int) returns (int) signals (zero, negative(int))
    if i < 0 then signal negative(-i)
    elseif i > 0 then return (i)
    elseif i = 0 then signal zero
    end
end signaller

classify = proc (i: int) returns (int) signals (zero)
    return (signaller(i) + 1)
end classify

fail_deep = proc () returns (int)
    signal failure(\"deep\")
end fail_deep

forward_failure = proc () returns (int)
    return (fail_deep() + 1)
end forward_failure";

    with_jit(src, |engine| {
        // SAFETY: both procedures exist with these signatures, and every buffer has TEST_SLOTS
        // slots. The JIT stays alive while the messages are read.
        unsafe {
            let classify = engine
                .get_function::<unsafe extern "C" fn(*mut u64, i64) -> u32>(&proc_symbol(
                    "classify",
                ))
                .expect("classify should exist");
            // classify declares zero too, but declaring a name doesn't pass it on (§12.2).
            for (i, message) in [
                (-5, &b"unhandled exception: negative"[..]),
                (0, b"unhandled exception: zero"),
            ] {
                let mut slots = [UNWRITTEN; TEST_SLOTS];
                assert_eq!(classify.call(slots.as_mut_ptr(), i), 1, "i = {i}");
                assert_eq!(string_bytes(slots[0]), message, "i = {i}");
            }
            let mut slots = [UNWRITTEN; TEST_SLOTS];
            assert_eq!(classify.call(slots.as_mut_ptr(), 7), 0);
            assert_eq!(slots[0], 8);

            let forward_failure = engine
                .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol(
                    "forward_failure",
                ))
                .expect("forward_failure should exist");
            let mut slots = [UNWRITTEN; TEST_SLOTS];
            assert_eq!(forward_failure.call(slots.as_mut_ptr()), 1);
            assert_eq!(string_bytes(slots[0]), b"deep");
        }
    });
}
