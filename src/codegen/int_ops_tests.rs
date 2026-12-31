//! Run the int operations, since the IR snapshots can't show that they compute the right
//! numbers or signal when they should.

use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;

use super::{CodeGen, CodeGenContext};
use crate::back_end::setup_target;
use crate::testing::utils::{
    TEST_SLOTS, analyze_str, jit_engine, proc0, proc1, proc1_outcome, proc2, proc2_outcome,
    read_sibling_fixture, string_bytes,
};

const FIXTURE: &str = "test_inputs/good/int_operations.clu";
const OPERATORS_FIXTURE: &str = "test_inputs/good/int_operators.clu";
const ABS_FIXTURE: &str = "test_inputs/good/abs_operations.clu";

const EDGES: [i64; 11] = [
    i64::MIN,
    i64::MIN + 1,
    -(1 << 32),
    -7,
    -2,
    -1,
    0,
    1,
    2,
    7,
    i64::MAX,
];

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

fn with_engine(run: impl FnOnce(&ExecutionEngine)) {
    with_fixture(FIXTURE, run);
}

type CheckedOp = fn(i64, i64) -> Option<i64>;
type Comparison = fn(&i64, &i64) -> bool;

fn nullary<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn() -> i64 + use<'a> {
    // SAFETY: the fixture's nullary procs take no arguments and return one CLU int (i64).
    let function = unsafe { proc0(engine, name) };
    move || function() as i64
}

fn unary<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(i64) -> i64 + use<'a> {
    // SAFETY: the fixture's unary procs take one CLU int (i64) and return one.
    let function = unsafe { proc1::<i64>(engine, name) };
    move |a| function(a) as i64
}

fn binary<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(i64, i64) -> i64 + use<'a> {
    // SAFETY: the fixture's binary procs take two CLU ints (i64) and return one.
    let function = unsafe { proc2::<i64, i64>(engine, name) };
    move |a, b| function(a, b) as i64
}

#[test]
fn arithmetic_matches_the_mathematical_result_when_it_fits() {
    with_engine(|engine| {
        let checked: [(&str, CheckedOp); 3] = [
            ("int_add", i64::checked_add),
            ("int_sub", i64::checked_sub),
            ("int_mul", i64::checked_mul),
        ];
        for (name, expected) in checked {
            let op = binary(engine, name);
            for a in EDGES {
                for b in EDGES {
                    if let Some(expected) = expected(a, b) {
                        assert_eq!(op(a, b), expected, "{name}({a}, {b})");
                    }
                }
            }
        }
        // int$power shares its loop with **, which power_tests covers in depth.
        let power = binary(engine, "int_power");
        assert_eq!(power(3, 4), 81);
        assert_eq!(power(-2, 3), -8);
        assert_eq!(power(5, 0), 1);
        assert_eq!(power(-2, 63), i64::MIN);
        let minus = unary(engine, "int_minus");
        for a in EDGES.into_iter().filter(|&a| a != i64::MIN) {
            assert_eq!(minus(a), -a, "int_minus({a})");
        }
    });
}

#[test]
fn abs_returns_the_magnitude_and_signals_overflow_for_int_min() {
    with_fixture(ABS_FIXTURE, |engine| {
        let abs = unary(engine, "int_abs");
        for a in EDGES.into_iter().filter(|&a| a != i64::MIN) {
            assert_eq!(abs(a), a.abs(), "int_abs({a})");
        }
        for name in ["abs_or_zero", "int_abs_value"] {
            let abs = unary(engine, name);
            for a in EDGES {
                assert_eq!(abs(a), a.checked_abs().unwrap_or(0), "{name}({a})");
            }
        }
    });
}

#[test]
fn div_and_mod_are_euclidean() {
    with_engine(|engine| {
        let div = binary(engine, "int_div");
        let modulo = binary(engine, "int_mod");
        // Truncating and floor division both disagree with these for some signs.
        assert_eq!((div(7, 2), modulo(7, 2)), (3, 1));
        assert_eq!((div(-7, 2), modulo(-7, 2)), (-4, 1));
        assert_eq!((div(7, -2), modulo(7, -2)), (-3, 1));
        assert_eq!((div(-7, -2), modulo(-7, -2)), (4, 1));
        assert_eq!(modulo(i64::MIN, -1), 0);
        assert_eq!(modulo(i64::MIN + 1, i64::MIN), 1);
        assert_eq!(modulo(-1, i64::MIN), i64::MAX);
        for a in EDGES {
            for b in EDGES.into_iter().filter(|&b| b != 0) {
                if let Some(expected) = a.checked_div_euclid(b) {
                    assert_eq!(div(a, b), expected, "int_div({a}, {b})");
                }
                let expected = if b == -1 { 0 } else { a.rem_euclid(b) };
                assert_eq!(modulo(a, b), expected, "int_mod({a}, {b})");
            }
        }
    });
}

#[test]
fn skipped_divisions_do_not_signal() {
    with_engine(|engine| {
        let divides = binary(engine, "divides");
        let quotient_or_zero = binary(engine, "quotient_or_zero");
        assert_eq!(divides(4, 0), 0);
        assert_eq!(divides(4, 2), 1);
        assert_eq!(divides(5, 2), 0);
        assert_eq!(quotient_or_zero(4, 0), 0);
        assert_eq!(quotient_or_zero(-4, 2), 0);
        assert_eq!(quotient_or_zero(7, 2), 3);
    });
}

#[test]
fn copy_returns_its_argument() {
    with_engine(|engine| {
        let copy = unary(engine, "int_copy");
        for a in EDGES {
            assert_eq!(copy(a), a);
        }
    });
}

#[test]
fn comparisons_are_signed() {
    with_engine(|engine| {
        let comparisons: [(&str, Comparison); 6] = [
            ("int_lt", i64::lt),
            ("int_le", i64::le),
            ("int_ge", i64::ge),
            ("int_gt", i64::gt),
            ("int_equal", i64::eq),
            ("int_similar", i64::eq),
        ];
        for (name, expected) in comparisons {
            let op = binary(engine, name);
            for a in EDGES {
                for b in EDGES {
                    let expected = i64::from(expected(&a, &b));
                    assert_eq!(op(a, b), expected, "{name}({a}, {b})");
                }
            }
        }
    });
}

#[test]
fn operations_compose_in_loops_and_conditions() {
    with_engine(|engine| {
        let sum = binary(engine, "sum_of_abs_below");
        assert_eq!(sum(3, 100), 12);
        // The limit stops the sum part-way.
        assert_eq!(sum(3, 5), 5);
        assert_eq!(sum(0, 100), 0);
    });
}

#[test]
fn operators_match_the_mathematical_result_when_it_fits() {
    with_fixture(OPERATORS_FIXTURE, |engine| {
        let checked: [(&str, CheckedOp); 3] = [
            ("op_add", i64::checked_add),
            ("op_sub", i64::checked_sub),
            ("op_mul", i64::checked_mul),
        ];
        for (name, expected) in checked {
            let op = binary(engine, name);
            for a in EDGES {
                for b in EDGES {
                    if let Some(expected) = expected(a, b) {
                        assert_eq!(op(a, b), expected, "{name}({a}, {b})");
                    }
                }
            }
        }
        let minus = unary(engine, "op_minus");
        for a in EDGES.into_iter().filter(|&a| a != i64::MIN) {
            assert_eq!(minus(a), -a, "op_minus({a})");
        }
    });
}

#[test]
fn operator_div_and_mod_are_euclidean() {
    with_fixture(OPERATORS_FIXTURE, |engine| {
        assert_eq!(nullary(engine, "neg_seven_div_two")(), -4);
        assert_eq!(nullary(engine, "neg_seven_mod_two")(), 1);
        assert_eq!(nullary(engine, "seven_div_neg_two")(), -3);
        assert_eq!(nullary(engine, "seven_mod_neg_two")(), 1);

        let div = binary(engine, "op_div");
        let modulo = binary(engine, "op_mod");
        assert_eq!((div(7, 2), modulo(7, 2)), (3, 1));
        assert_eq!((div(-7, 2), modulo(-7, 2)), (-4, 1));
        assert_eq!((div(7, -2), modulo(7, -2)), (-3, 1));
        assert_eq!((div(-7, -2), modulo(-7, -2)), (4, 1));
        assert_eq!(modulo(i64::MIN, -1), 0);
        assert_eq!(modulo(i64::MIN + 1, i64::MIN), 1);
        assert_eq!(modulo(-1, i64::MIN), i64::MAX);
        for a in EDGES {
            for b in EDGES.into_iter().filter(|&b| b != 0) {
                if let Some(expected) = a.checked_div_euclid(b) {
                    assert_eq!(div(a, b), expected, "op_div({a}, {b})");
                }
                let expected = if b == -1 { 0 } else { a.rem_euclid(b) };
                assert_eq!(modulo(a, b), expected, "op_mod({a}, {b})");
            }
        }
    });
}

#[test]
fn skipped_operator_divisions_do_not_signal() {
    with_fixture(OPERATORS_FIXTURE, |engine| {
        let divides = binary(engine, "divides_op");
        let quotient_or_zero = binary(engine, "quotient_or_zero_op");
        assert_eq!(divides(4, 0), 0);
        assert_eq!(divides(4, 2), 1);
        assert_eq!(divides(5, 2), 0);
        assert_eq!(quotient_or_zero(4, 0), 0);
        assert_eq!(quotient_or_zero(-4, 2), 0);
        assert_eq!(quotient_or_zero(7, 2), 3);
    });
}

#[test]
fn operators_compose_in_loops_and_conditions() {
    with_fixture(OPERATORS_FIXTURE, |engine| {
        let sum = binary(engine, "sum_of_abs_below_op");
        assert_eq!(sum(3, 100), 12);
        assert_eq!(sum(3, 5), 5);
        assert_eq!(sum(0, 100), 0);

        let odd_squares = unary(engine, "sum_odd_squares_below");
        assert_eq!(odd_squares(0), 0);
        assert_eq!(odd_squares(10), 10);
        assert_eq!(odd_squares(26), 35);
    });
}

/// The cases that must signal, as (case name, fixture, proc, arguments, expected signal).
const SIGNALS: &[(&str, &str, &str, &[i64], &str)] = &[
    (
        "add_overflow",
        FIXTURE,
        "int_add",
        &[i64::MAX, 1],
        "overflow",
    ),
    (
        "add_underflow",
        FIXTURE,
        "int_add",
        &[i64::MIN, -1],
        "overflow",
    ),
    (
        "sub_overflow",
        FIXTURE,
        "int_sub",
        &[i64::MIN, 1],
        "overflow",
    ),
    (
        "sub_from_zero",
        FIXTURE,
        "int_sub",
        &[0, i64::MIN],
        "overflow",
    ),
    (
        "mul_overflow",
        FIXTURE,
        "int_mul",
        &[1 << 32, 1 << 31],
        "overflow",
    ),
    (
        "mul_min_by_minus_one",
        FIXTURE,
        "int_mul",
        &[i64::MIN, -1],
        "overflow",
    ),
    ("minus_min", FIXTURE, "int_minus", &[i64::MIN], "overflow"),
    ("abs_min", ABS_FIXTURE, "int_abs", &[i64::MIN], "overflow"),
    ("div_by_zero", FIXTURE, "int_div", &[1, 0], "zero_divide"),
    (
        "div_zero_by_zero",
        FIXTURE,
        "int_div",
        &[0, 0],
        "zero_divide",
    ),
    (
        "div_min_by_minus_one",
        FIXTURE,
        "int_div",
        &[i64::MIN, -1],
        "overflow",
    ),
    ("mod_by_zero", FIXTURE, "int_mod", &[1, 0], "zero_divide"),
    (
        "power_negative_exponent",
        FIXTURE,
        "int_power",
        &[2, -1],
        "negative_exponent",
    ),
    (
        "power_negative_exponent_of_zero",
        FIXTURE,
        "int_power",
        &[0, -1],
        "negative_exponent",
    ),
    ("power_overflow", FIXTURE, "int_power", &[2, 63], "overflow"),
    (
        "power_overflow_odd_bits",
        FIXTURE,
        "int_power",
        &[3, 40],
        "overflow",
    ),
    (
        "power_overflow_on_square",
        FIXTURE,
        "int_power",
        &[1 << 32, 2],
        "overflow",
    ),
    (
        "power_min_squared",
        FIXTURE,
        "int_power",
        &[i64::MIN, 2],
        "overflow",
    ),
    (
        "power_operator_overflow",
        FIXTURE,
        "power_operator",
        &[2, 63],
        "overflow",
    ),
    (
        "power_operator_negative_exponent",
        FIXTURE,
        "power_operator",
        &[2, -1],
        "negative_exponent",
    ),
    (
        "discarded_add_overflow",
        FIXTURE,
        "add_discarded",
        &[i64::MAX, 1],
        "overflow",
    ),
    (
        "op_add_overflow",
        OPERATORS_FIXTURE,
        "op_add",
        &[i64::MAX, 1],
        "overflow",
    ),
    (
        "op_add_underflow",
        OPERATORS_FIXTURE,
        "op_add",
        &[i64::MIN, -1],
        "overflow",
    ),
    (
        "op_sub_overflow",
        OPERATORS_FIXTURE,
        "op_sub",
        &[i64::MIN, 1],
        "overflow",
    ),
    (
        "op_sub_from_zero",
        OPERATORS_FIXTURE,
        "op_sub",
        &[0, i64::MIN],
        "overflow",
    ),
    (
        "op_mul_overflow",
        OPERATORS_FIXTURE,
        "op_mul",
        &[1 << 32, 1 << 31],
        "overflow",
    ),
    (
        "op_mul_min_by_minus_one",
        OPERATORS_FIXTURE,
        "op_mul",
        &[i64::MIN, -1],
        "overflow",
    ),
    (
        "op_minus_min",
        OPERATORS_FIXTURE,
        "op_minus",
        &[i64::MIN],
        "overflow",
    ),
    (
        "op_div_by_zero",
        OPERATORS_FIXTURE,
        "op_div",
        &[1, 0],
        "zero_divide",
    ),
    (
        "op_div_zero_by_zero",
        OPERATORS_FIXTURE,
        "op_div",
        &[0, 0],
        "zero_divide",
    ),
    (
        "op_div_min_by_minus_one",
        OPERATORS_FIXTURE,
        "op_div",
        &[i64::MIN, -1],
        "overflow",
    ),
    (
        "op_mod_by_zero",
        OPERATORS_FIXTURE,
        "op_mod",
        &[1, 0],
        "zero_divide",
    ),
    (
        "op_mod_zero_by_zero",
        OPERATORS_FIXTURE,
        "op_mod",
        &[0, 0],
        "zero_divide",
    ),
];

/// Cases that run near the signal boundary and must return normally, so an implementation that
/// always signalled couldn't pass `operations_signal_on_error`.
const NO_SIGNALS: &[(&str, &str, &str, &[i64])] = &[
    ("add_to_max", FIXTURE, "int_add", &[i64::MAX - 1, 1]),
    ("mul_to_min", FIXTURE, "int_mul", &[1 << 32, -(1 << 31)]),
    ("discarded_add", FIXTURE, "add_discarded", &[i64::MAX, 0]),
    ("div_min_by_one", FIXTURE, "int_div", &[i64::MIN, 1]),
    ("mod_min_by_minus_one", FIXTURE, "int_mod", &[i64::MIN, -1]),
    ("power_to_max_bit", FIXTURE, "int_power", &[2, 62]),
    ("power_to_min", FIXTURE, "int_power", &[-2, 63]),
    (
        "power_operator_to_min",
        FIXTURE,
        "power_operator",
        &[-2, 63],
    ),
    (
        "op_add_to_max",
        OPERATORS_FIXTURE,
        "op_add",
        &[i64::MAX - 1, 1],
    ),
    (
        "op_sub_to_min",
        OPERATORS_FIXTURE,
        "op_sub",
        &[i64::MIN + 1, 1],
    ),
    (
        "op_mul_to_min",
        OPERATORS_FIXTURE,
        "op_mul",
        &[1 << 32, -(1 << 31)],
    ),
    (
        "op_minus_min_plus_one",
        OPERATORS_FIXTURE,
        "op_minus",
        &[i64::MIN + 1],
    ),
    (
        "op_div_min_by_one",
        OPERATORS_FIXTURE,
        "op_div",
        &[i64::MIN, 1],
    ),
    (
        "op_mod_min_by_minus_one",
        OPERATORS_FIXTURE,
        "op_mod",
        &[i64::MIN, -1],
    ),
];

fn call_int_proc(
    engine: &ExecutionEngine,
    case: &str,
    name: &str,
    args: &[i64],
) -> (u32, [u64; TEST_SLOTS]) {
    // SAFETY: every int test proc takes one or two CLU ints (`i64`) and writes at most 1 slot.
    unsafe {
        match args {
            [a] => proc1_outcome::<i64>(engine, name)(*a),
            [a, b] => proc2_outcome::<i64, i64>(engine, name)(*a, *b),
            _ => panic!("{case} has {} arguments", args.len()),
        }
    }
}

#[test]
fn operations_signal_on_error() {
    for fixture in [FIXTURE, OPERATORS_FIXTURE, ABS_FIXTURE] {
        with_fixture(fixture, |engine| {
            for (case, case_fixture, name, args, signal) in SIGNALS {
                if *case_fixture != fixture {
                    continue;
                }
                let (status, slots) = call_int_proc(engine, case, name, args);
                assert_eq!(status, 1, "{case} should fail with unhandled {signal}");
                let message = unsafe { string_bytes(slots[0]) };
                assert_eq!(
                    message,
                    format!("unhandled exception: {signal}").as_bytes(),
                    "{case}"
                );
            }
            for (case, case_fixture, name, args) in NO_SIGNALS {
                if *case_fixture != fixture {
                    continue;
                }
                let (status, _) = call_int_proc(engine, case, name, args);
                assert_eq!(status, 0, "{case} should return normally");
            }
        });
    }
}

#[test]
fn caught_and_resignaled_int_signals() {
    with_fixture("test_inputs/good/builtin_inline_signals.clu", |engine| {
        // SAFETY: each proc's parameters match the fixture's signature and write at most 1 slot.
        unsafe {
            let safe_div = proc2::<i64, i64>(engine, "safe_div");
            assert_eq!(safe_div(10, 2) as i64, 5);
            assert_eq!(safe_div(10, 0) as i64, 0);

            let add_or_name = proc2::<i64, i64>(engine, "add_or_name");
            assert_eq!(string_bytes(add_or_name(1, 2)), b"ok");
            assert_eq!(string_bytes(add_or_name(i64::MAX, 1)), b"overflow");

            let resignal_div = proc2_outcome::<i64, i64>(engine, "resignal_div");
            let (status, slots) = resignal_div(10, 2);
            assert_eq!(status, 0);
            assert_eq!(slots[0] as i64, 5);
            let (status, _) = resignal_div(10, 0);
            assert_eq!(status, 2);

            let unhandled_div = proc1_outcome::<i64>(engine, "unhandled_div");
            let (status, slots) = unhandled_div(2);
            assert_eq!(status, 0);
            assert_eq!(slots[0] as i64, 5);
            let (status, slots) = unhandled_div(0);
            assert_eq!(status, 1);
            assert_eq!(string_bytes(slots[0]), b"unhandled exception: zero_divide");
        }
    });
}
