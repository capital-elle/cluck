//! Run the bool, char, and null operations and operators, since IR snapshots alone cannot show
//! unsigned char ordering or `char$i2c` signals.

use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;

use super::{CodeGen, CodeGenContext};
use crate::back_end::setup_target;
use crate::testing::utils::{
    analyze_str, jit_engine, proc0, proc1, proc1_outcome, proc2, read_sibling_fixture,
    string_bytes, with_jit,
};

const BOOL_FIXTURE: &str = "test_inputs/good/bool_operations.clu";
const CHAR_FIXTURE: &str = "test_inputs/good/char_operations.clu";
const NULL_FIXTURE: &str = "test_inputs/good/null_operations.clu";
const OPERATORS_FIXTURE: &str = "test_inputs/good/bool_char_null_operators.clu";

const CHAR_EDGES: [u8; 5] = [0, b'a', 127, 128, 255];

fn with_fixture(fixture: &str, run: impl FnOnce(&ExecutionEngine)) {
    let src = read_sibling_fixture(file!(), fixture);
    let llvm_ctx = Context::create();
    let codegen_ctx = CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target());
    let (module, _) = analyze_str(&src);
    module
        .expect("fixture should analyze")
        .codegen(&codegen_ctx)
        .expect("fixture should compile");
    codegen_ctx
        .module
        .verify()
        .expect("generated module should verify");
    run(&jit_engine(&codegen_ctx.module));
}

fn slot_byte(word: u64) -> u8 {
    word.to_ne_bytes()[0]
}

fn slot_bool(word: u64) -> bool {
    match slot_byte(word) {
        0 => false,
        1 => true,
        byte => panic!("CLU bool slot held {byte:#x}, expected 0 or 1"),
    }
}

fn nullary_bool<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn() -> bool + use<'a> {
    // SAFETY: the fixture's nullary procs return a CLU bool (1 byte at slot 0).
    let function = unsafe { proc0(engine, name) };
    move || slot_bool(function())
}

fn unary_bool<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(bool) -> bool + use<'a> {
    // SAFETY: the fixture's unary bool procs take and return one CLU bool.
    let function = unsafe { proc1::<bool>(engine, name) };
    move |a| slot_bool(function(a))
}

fn binary_bool<'a>(
    engine: &'a ExecutionEngine,
    name: &str,
) -> impl Fn(bool, bool) -> bool + use<'a> {
    // SAFETY: the fixture's binary bool procs take two CLU bools and return one.
    let function = unsafe { proc2::<bool, bool>(engine, name) };
    move |a, b| slot_bool(function(a, b))
}

fn char_cmp<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(u8, u8) -> bool + use<'a> {
    // SAFETY: the fixture's char comparison procs take two CLU chars (u8) and return a CLU bool.
    let function = unsafe { proc2::<u8, u8>(engine, name) };
    move |a, b| slot_bool(function(a, b))
}

#[test]
fn bool_operations_follow_truth_tables() {
    with_fixture(BOOL_FIXTURE, |engine| {
        let and = binary_bool(engine, "bool_and");
        let or = binary_bool(engine, "bool_or");
        let equal = binary_bool(engine, "bool_equal");
        let similar = binary_bool(engine, "bool_similar");
        let not = unary_bool(engine, "bool_not");
        let copy = unary_bool(engine, "bool_copy");

        for a in [false, true] {
            assert_eq!(not(a), !a, "bool_not({a})");
            assert_eq!(copy(a), a, "bool_copy({a})");
            for b in [false, true] {
                assert_eq!(and(a, b), a && b, "bool_and({a}, {b})");
                assert_eq!(or(a, b), a || b, "bool_or({a}, {b})");
                assert_eq!(equal(a, b), a == b, "bool_equal({a}, {b})");
                assert_eq!(similar(a, b), a == b, "bool_similar({a}, {b})");
            }
        }

        // SAFETY: bool_and_eager and bool_or_eager take an i64 and return a CLU bool.
        let and_eager = unsafe { proc1::<i64>(engine, "bool_and_eager") };
        let or_eager = unsafe { proc1::<i64>(engine, "bool_or_eager") };
        assert!(!slot_bool(and_eager(0)));
        assert!(slot_bool(or_eager(0)));
    });
}

#[test]
fn char_conversions_and_copy_handle_full_byte_range() {
    with_fixture(CHAR_FIXTURE, |engine| {
        // SAFETY: char_i2c takes an i64 and returns a u8 char; char_c2i reverses it; char_copy takes
        // and returns a u8 char; safe_roundtrip takes an i64 and returns a CLU bool.
        let i2c = unsafe { proc1::<i64>(engine, "char_i2c") };
        let c2i = unsafe { proc1::<u8>(engine, "char_c2i") };
        let copy = unsafe { proc1::<u8>(engine, "char_copy") };
        let safe_roundtrip = unsafe { proc1::<i64>(engine, "safe_roundtrip") };

        for byte in [0u8, 1, b'a', 127, 128, 255] {
            assert_eq!(c2i(byte) as i64, i64::from(byte), "char_c2i({byte})");
            assert_eq!(slot_byte(i2c(i64::from(byte))), byte, "char_i2c({byte})");
            assert_eq!(slot_byte(copy(byte)), byte, "char_copy({byte})");
            assert!(slot_bool(safe_roundtrip(i64::from(byte))));
        }

        // Skipped char$i2c in cand does not signal on out-of-range inputs.
        assert!(!slot_bool(safe_roundtrip(-1)));
        assert!(!slot_bool(safe_roundtrip(256)));
    });
}

#[test]
fn char_comparisons_are_unsigned() {
    with_fixture(CHAR_FIXTURE, |engine| {
        type CharPred = fn(&u8, &u8) -> bool;
        let ops: [(&str, CharPred); 6] = [
            ("char_lt", u8::lt),
            ("char_le", u8::le),
            ("char_ge", u8::ge),
            ("char_gt", u8::gt),
            ("char_equal", u8::eq),
            ("char_similar", u8::eq),
        ];
        for (name, expected) in ops {
            let op = char_cmp(engine, name);
            for a in CHAR_EDGES {
                for b in CHAR_EDGES {
                    assert_eq!(op(a, b), expected(&a, &b), "{name}({a}, {b})");
                }
            }
        }
        assert!(char_cmp(engine, "char_gt")(255, b'a'));
    });
}

#[test]
fn null_operations_return_expected_constants() {
    with_fixture(NULL_FIXTURE, |engine| {
        assert!(nullary_bool(engine, "null_equal")());
        assert!(nullary_bool(engine, "null_similar")());
        assert!(nullary_bool(engine, "null_copy_is_equal")());

        // SAFETY: these procs take one i64 and return a CLU bool.
        let trap_lhs = unsafe { proc1::<i64>(engine, "null_equal_trap_lhs") };
        let trap_rhs = unsafe { proc1::<i64>(engine, "null_equal_trap_rhs") };
        let similar_rhs = unsafe { proc1::<i64>(engine, "null_similar_trap_rhs") };
        assert!(slot_bool(trap_lhs(0)));
        assert!(slot_bool(trap_rhs(255)));
        assert!(slot_bool(similar_rhs(0)));
    });
}

/// Parity and signal tests for bool, char, and null operators.
mod operators {
    use super::*;

    #[test]
    fn char_operators_are_unsigned_and_match_u8_order() {
        with_fixture(OPERATORS_FIXTURE, |engine| {
            assert!(nullary_bool(engine, "high_char_gt_a")());

            type CharPred = fn(&u8, &u8) -> bool;
            let ops: [(&str, CharPred); 10] = [
                ("op_char_eq", |a, b| a == b),
                ("op_char_ne", |a, b| a != b),
                ("op_char_lt", |a, b| a < b),
                ("op_char_le", |a, b| a <= b),
                ("op_char_ge", |a, b| a >= b),
                ("op_char_gt", |a, b| a > b),
                ("op_char_not_lt", |a, b| !(a < b)),
                ("op_char_not_le", |a, b| !(a <= b)),
                ("op_char_not_ge", |a, b| !(a >= b)),
                ("op_char_not_gt", |a, b| !(a > b)),
            ];
            for (name, expected) in ops {
                let op = char_cmp(engine, name);
                for a in CHAR_EDGES {
                    for b in CHAR_EDGES {
                        assert_eq!(op(a, b), expected(&a, &b), "{name}({a}, {b})");
                    }
                }
            }
        });
    }

    #[test]
    fn bool_and_null_operators_match_operations() {
        with_fixture(OPERATORS_FIXTURE, |engine| {
            let eq = binary_bool(engine, "op_bool_eq");
            let ne = binary_bool(engine, "op_bool_ne");
            let and = binary_bool(engine, "op_bool_and");
            let or = binary_bool(engine, "op_bool_or");
            let not = unary_bool(engine, "op_bool_not");

            for a in [false, true] {
                assert_eq!(not(a), !a, "op_bool_not({a})");
                for b in [false, true] {
                    assert_eq!(eq(a, b), a == b, "op_bool_eq({a}, {b})");
                    assert_eq!(ne(a, b), a != b, "op_bool_ne({a}, {b})");
                    assert_eq!(and(a, b), a && b, "op_bool_and({a}, {b})");
                    assert_eq!(or(a, b), a || b, "op_bool_or({a}, {b})");
                }
            }

            assert!(nullary_bool(engine, "op_null_eq")());
            assert!(!nullary_bool(engine, "op_null_ne")());

            // SAFETY: these procs take one i64 and return a CLU bool.
            let and_eager = unsafe { proc1::<i64>(engine, "op_bool_and_eager") };
            let or_eager = unsafe { proc1::<i64>(engine, "op_bool_or_eager") };
            let null_eq_lhs = unsafe { proc1::<i64>(engine, "op_null_eq_trap_lhs") };
            let null_eq_rhs = unsafe { proc1::<i64>(engine, "op_null_eq_trap_rhs") };
            let null_ne_rhs = unsafe { proc1::<i64>(engine, "op_null_ne_trap_rhs") };
            assert!(!slot_bool(and_eager(0)));
            assert!(slot_bool(or_eager(0)));
            assert!(slot_bool(null_eq_lhs(0)));
            assert!(slot_bool(null_eq_rhs(255)));
            assert!(!slot_bool(null_ne_rhs(255)));
        });
    }

    pub(super) const SIGNALS: &[(&str, &str, &str, i64)] = &[
        (
            "op_bool_and_eager_trap",
            OPERATORS_FIXTURE,
            "op_bool_and_eager",
            -1,
        ),
        (
            "op_bool_or_eager_trap",
            OPERATORS_FIXTURE,
            "op_bool_or_eager",
            256,
        ),
        (
            "op_null_eq_trap_lhs",
            OPERATORS_FIXTURE,
            "op_null_eq_trap_lhs",
            -1,
        ),
        (
            "op_null_eq_trap_rhs",
            OPERATORS_FIXTURE,
            "op_null_eq_trap_rhs",
            256,
        ),
        (
            "op_null_ne_trap_rhs",
            OPERATORS_FIXTURE,
            "op_null_ne_trap_rhs",
            -1,
        ),
    ];

    pub(super) const NO_SIGNALS: &[(&str, &str, &str, i64)] = &[
        (
            "op_bool_and_eager_ok",
            OPERATORS_FIXTURE,
            "op_bool_and_eager",
            0,
        ),
        (
            "op_bool_or_eager_ok",
            OPERATORS_FIXTURE,
            "op_bool_or_eager",
            255,
        ),
        (
            "op_null_eq_ok_lhs",
            OPERATORS_FIXTURE,
            "op_null_eq_trap_lhs",
            0,
        ),
        (
            "op_null_ne_ok_rhs",
            OPERATORS_FIXTURE,
            "op_null_ne_trap_rhs",
            255,
        ),
    ];
}

const SIGNALS: &[(&str, &str, &str, i64)] = &[
    ("bool_and_eager_trap", BOOL_FIXTURE, "bool_and_eager", -1),
    ("bool_or_eager_trap", BOOL_FIXTURE, "bool_or_eager", 256),
    ("i2c_min", CHAR_FIXTURE, "char_i2c", i64::MIN),
    ("i2c_negative_one", CHAR_FIXTURE, "char_i2c", -1),
    ("i2c_256", CHAR_FIXTURE, "char_i2c", 256),
    ("i2c_max", CHAR_FIXTURE, "char_i2c", i64::MAX),
    ("i2c_discarded_negative", CHAR_FIXTURE, "i2c_discarded", -1),
    ("i2c_discarded_256", CHAR_FIXTURE, "i2c_discarded", 256),
    (
        "null_equal_trap_lhs",
        NULL_FIXTURE,
        "null_equal_trap_lhs",
        -1,
    ),
    (
        "null_equal_trap_rhs",
        NULL_FIXTURE,
        "null_equal_trap_rhs",
        256,
    ),
    (
        "null_similar_trap_rhs",
        NULL_FIXTURE,
        "null_similar_trap_rhs",
        -1,
    ),
    ("null_copy_trap", NULL_FIXTURE, "null_copy_trap", 256),
];

const NO_SIGNALS: &[(&str, &str, &str, i64)] = &[
    ("bool_and_eager_ok", BOOL_FIXTURE, "bool_and_eager", 0),
    ("bool_or_eager_ok", BOOL_FIXTURE, "bool_or_eager", 255),
    ("i2c_0", CHAR_FIXTURE, "char_i2c", 0),
    ("i2c_128", CHAR_FIXTURE, "char_i2c", 128),
    ("i2c_255", CHAR_FIXTURE, "char_i2c", 255),
    ("i2c_discarded_0", CHAR_FIXTURE, "i2c_discarded", 0),
    ("i2c_discarded_255", CHAR_FIXTURE, "i2c_discarded", 255),
    ("null_equal_ok_lhs", NULL_FIXTURE, "null_equal_trap_lhs", 0),
    (
        "null_equal_ok_rhs",
        NULL_FIXTURE,
        "null_equal_trap_rhs",
        255,
    ),
    ("null_copy_ok", NULL_FIXTURE, "null_copy_trap", 128),
];

#[test]
fn out_of_range_i2c_and_null_argument_signals() {
    for fixture in [BOOL_FIXTURE, CHAR_FIXTURE, NULL_FIXTURE, OPERATORS_FIXTURE] {
        with_fixture(fixture, |engine| {
            for (case, case_fixture, name, arg) in SIGNALS.iter().chain(operators::SIGNALS) {
                if *case_fixture != fixture {
                    continue;
                }
                // SAFETY: every signal and no-signal test proc takes one CLU int (i64) and writes
                // at most 1 slot.
                let (status, slots) = unsafe { proc1_outcome::<i64>(engine, name)(*arg) };
                assert_eq!(status, 1, "{case} should fail with unhandled illegal_char");
                let message = unsafe { string_bytes(slots[0]) };
                assert_eq!(message, b"unhandled exception: illegal_char", "{case}");
            }
            for (case, case_fixture, name, arg) in NO_SIGNALS.iter().chain(operators::NO_SIGNALS) {
                if *case_fixture != fixture {
                    continue;
                }
                // SAFETY: every signal and no-signal test proc takes one CLU int (i64) and writes
                // at most 1 slot.
                let (status, _) = unsafe { proc1_outcome::<i64>(engine, name)(*arg) };
                assert_eq!(status, 0, "{case} should return normally");
            }
        });
    }
}

#[test]
fn caught_and_unhandled_char_signals() {
    with_fixture("test_inputs/good/builtin_inline_signals.clu", |engine| {
        // SAFETY: each proc takes one CLU int (i64) and writes at most 1 slot.
        unsafe {
            let safe_i2c = proc1::<i64>(engine, "safe_i2c");
            assert_eq!(slot_byte(safe_i2c(65)), b'A');
            assert_eq!(slot_byte(safe_i2c(-1)), b'?');
            assert_eq!(slot_byte(safe_i2c(256)), b'?');

            let unhandled_i2c = proc1_outcome::<i64>(engine, "unhandled_i2c");
            let (status, slots) = unhandled_i2c(65);
            assert_eq!(status, 0);
            assert_eq!(slot_byte(slots[0]), b'A');
            let (status, slots) = unhandled_i2c(256);
            assert_eq!(status, 1);
            assert_eq!(string_bytes(slots[0]), b"unhandled exception: illegal_char");
        }
    });
}

#[test]
fn not_inverts_bools_alone_and_inside_cand_and_cor() {
    let fixture = read_sibling_fixture(file!(), "test_inputs/good/boolean_not.clu");
    let src = format!(
        "{fixture}\ncheck = proc() returns (int)
          if invert(true) then return (1) end
          if ~invert(false) then return (2) end
          if composed(true, false) then return (3) end
          if ~composed(true, true) then return (4) end
          if ~composed(false, false) then return (5) end
          if ~literals() then return (6) end
          if nested_cand(false, false) then return (7) end
          if nested_cand(false, true) then return (8) end
          if ~nested_cand(true, false) then return (9) end
          if nested_cand(true, true) then return (10) end
          if ~nested_cor(false, false) then return (11) end
          if nested_cor(false, true) then return (12) end
          if ~nested_cor(true, false) then return (13) end
          if ~nested_cor(true, true) then return (14) end
          return (0)
        end check"
    );
    with_jit(&src, |engine| {
        // SAFETY: check takes no arguments.
        let result = unsafe { proc0(engine, "check")() };
        assert_eq!(result, 0);
    });
}
