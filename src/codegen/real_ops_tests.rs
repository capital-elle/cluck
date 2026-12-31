//! Run the real operations, since the IR snapshots can't show that they compute the right
//! numbers or signal when they should.

use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;

use super::{CodeGen, CodeGenContext};
use crate::back_end::setup_target;
use crate::testing::utils::{
    TEST_SLOTS, analyze_str, jit_engine, proc0, proc1, proc1_outcome, proc2, proc2_outcome,
    read_sibling_fixture, string_bytes, with_jit,
};

const FIXTURE: &str = "test_inputs/good/real_operations.clu";
const OPERATORS_FIXTURE: &str = "test_inputs/good/real_operators.clu";

/// -2^63, the least int, which is also exactly a real.
const LEAST_INT: f64 = i64::MIN as f64;

type Comparison = fn(&f64, &f64) -> bool;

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

fn unary<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(f64) -> f64 + use<'a> {
    // SAFETY: the fixture's unary real procs take one CLU real (f64) and return one.
    let function = unsafe { proc1::<f64>(engine, name) };
    move |a| f64::from_bits(function(a))
}

fn binary<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(f64, f64) -> f64 + use<'a> {
    // SAFETY: the fixture's binary real procs take two CLU reals (f64) and return one.
    let function = unsafe { proc2::<f64, f64>(engine, name) };
    move |a, b| f64::from_bits(function(a, b))
}

fn to_int<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(f64) -> i64 + use<'a> {
    // SAFETY: the fixture's conversions to int take one CLU real (f64) and return a CLU int.
    let function = unsafe { proc1::<f64>(engine, name) };
    move |a| function(a) as i64
}

#[test]
fn arithmetic_matches_ieee_arithmetic_when_it_is_in_range() {
    with_engine(|engine| {
        assert_eq!(binary(engine, "real_add")(1.5, 2.25), 3.75);
        assert_eq!(binary(engine, "real_sub")(1.5, 2.25), -0.75);
        assert_eq!(binary(engine, "real_mul")(1.5, -4.0), -6.0);
        assert_eq!(binary(engine, "real_div")(1.0, 3.0), 1.0 / 3.0);
        assert_eq!(unary(engine, "real_minus")(2.5), -2.5);
        assert_eq!(unary(engine, "real_copy")(2.5), 2.5);
        let power = binary(engine, "real_power");
        assert_eq!(power(2.0, 0.5), 2.0_f64.sqrt());
        assert_eq!(power(-2.0, 3.0), -8.0);
        assert_eq!(power(0.0, 0.0), 1.0);
    });
}

#[test]
fn abs_clears_the_sign_of_every_real() {
    with_fixture("test_inputs/good/abs_operations.clu", |engine| {
        for name in ["real_abs", "real_abs_value"] {
            let abs = unary(engine, name);
            for r in [2.5, 0.0, f64::MIN_POSITIVE, f64::MAX] {
                // Compare bits, since -0.0 = 0.0.
                assert_eq!(abs(r).to_bits(), r.to_bits(), "{name}({r})");
                assert_eq!(abs(-r).to_bits(), r.to_bits(), "{name}(-{r})");
            }
        }
    });
}

#[test]
fn r2i_rounds_to_nearest_and_ties_toward_zero() {
    with_engine(|engine| {
        let r2i = to_int(engine, "real_r2i");
        // 1.5 tells this apart from rounding ties to even, and 2.5 from rounding them away
        // from zero.
        for (r, expected) in [
            (1.5, 1),
            (2.5, 2),
            (-2.5, -2),
            (2.6, 3),
            (-2.6, -3),
            (2.4, 2),
            (-0.5, 0),
            // floor(r + 0.5) gets these two wrong.
            (0.49999999999999994, 0),
            (4503599627370497.0, 4503599627370497),
            (LEAST_INT, i64::MIN),
            // The greatest real below 2^63.
            (9223372036854774784.0, 9223372036854774784),
        ] {
            assert_eq!(r2i(r), expected, "r2i({r})");
        }
    });
}

#[test]
fn trunc_rounds_toward_zero() {
    with_engine(|engine| {
        let trunc = to_int(engine, "real_trunc");
        assert_eq!(trunc(2.9), 2);
        assert_eq!(trunc(-2.9), -2);
        assert_eq!(trunc(LEAST_INT), i64::MIN);
    });
}

#[test]
fn i2r_rounds_to_the_nearest_real() {
    with_engine(|engine| {
        // SAFETY: real_i2r takes one CLU int (i64) and returns a CLU real.
        let i2r = unsafe { proc1::<i64>(engine, "real_i2r") };
        assert_eq!(f64::from_bits(i2r(-3)), -3.0);
        assert_eq!(f64::from_bits(i2r(i64::MAX)), -LEAST_INT);
    });
}

#[test]
fn comparisons_order_reals() {
    with_engine(|engine| {
        let comparisons: [(&str, Comparison); 6] = [
            ("real_lt", f64::lt),
            ("real_le", f64::le),
            ("real_ge", f64::ge),
            ("real_gt", f64::gt),
            ("real_equal", f64::eq),
            ("real_similar", f64::eq),
        ];
        let values = [-1.5, -0.0, 0.0, 1.0, 1.5];
        for (name, expected) in comparisons {
            let op = binary(engine, name);
            for a in values {
                for b in values {
                    let got = op(a, b).to_bits();
                    assert_eq!(got, u64::from(expected(&a, &b)), "{name}({a}, {b})");
                }
            }
        }
    });
}

#[test]
fn operations_compose_in_loops_and_conditions() {
    with_engine(|engine| {
        // SAFETY: mean_up_to takes one CLU int (i64) and returns one.
        let mean = unsafe { proc1::<i64>(engine, "mean_up_to") };
        // 2.5 and 1.5 are ties, so they round toward zero.
        assert_eq!(mean(4), 2);
        assert_eq!(mean(2), 1);
        assert_eq!(mean(5), 3);
        let quotient_or_zero = binary(engine, "quotient_or_zero");
        assert_eq!(quotient_or_zero(1.0, 0.0), 0.0);
        assert_eq!(quotient_or_zero(-1.0, 2.0), 0.0);
        assert_eq!(quotient_or_zero(1.0, 2.0), 0.5);
    });
}

#[test]
fn operators_match_the_real_operations() {
    with_fixture(OPERATORS_FIXTURE, |engine| {
        assert_eq!(binary(engine, "op_add")(1.5, 2.25), 3.75);
        assert_eq!(binary(engine, "op_sub")(1.5, 2.25), -0.75);
        assert_eq!(binary(engine, "op_mul")(1.5, -4.0), -6.0);
        assert_eq!(binary(engine, "op_div")(1.0, 3.0), 1.0 / 3.0);
        assert_eq!(binary(engine, "op_power")(-2.0, 3.0), -8.0);
        assert_eq!(unary(engine, "op_minus")(2.5), -2.5);
    });
}

#[test]
fn results_just_inside_the_range_round_onto_its_edges() {
    with_engine(|engine| {
        let add = binary(engine, "real_add");
        let sub = binary(engine, "real_sub");
        let mul = binary(engine, "real_mul");
        let div = binary(engine, "real_div");
        let below_max = 1.7976931348623155e308;
        for (got, expected) in [
            (add(f64::MAX, -1.0), f64::MAX),
            (add(f64::MAX, 0.0), f64::MAX),
            (add(-f64::MAX, -0.0), -f64::MAX),
            // Exactly Real_Max, and then just below it.
            (add(below_max, 1.99584030953472e292), f64::MAX),
            (add(below_max, 1.9958403095347196e292), f64::MAX),
            (sub(f64::MAX, 1.0), f64::MAX),
            (mul(1.2, 1.4980776123852631e308), f64::MAX),
            (mul(2.0, 8.988465674311579e307), f64::MAX),
            (mul(0.51, 4.3628899186415716e-308), f64::MIN_POSITIVE),
            (mul(0.5, 4.450147717014403e-308), f64::MIN_POSITIVE),
            (div(1.3482698511467367e308, 0.75), f64::MAX),
            (div(f64::MIN_POSITIVE, -1.0), -f64::MIN_POSITIVE),
        ] {
            assert_eq!(got.to_bits(), expected.to_bits(), "{got} != {expected}");
        }
    });
}

/// The cases that must signal, as (case name, fixture, proc, arguments, expected signal).
const SIGNALS: &[(&str, &str, &str, &[f64], &str)] = &[
    (
        "add_overflow",
        FIXTURE,
        "real_add",
        &[f64::MAX, f64::MAX],
        "overflow",
    ),
    (
        "add_underflow",
        FIXTURE,
        "real_add",
        &[3.0e-308, -2.5e-308],
        "underflow",
    ),
    (
        "sub_overflow",
        FIXTURE,
        "real_sub",
        &[-f64::MAX, f64::MAX],
        "overflow",
    ),
    (
        "mul_overflow",
        FIXTURE,
        "real_mul",
        &[1e200, -1e200],
        "overflow",
    ),
    (
        "mul_underflow_to_zero",
        FIXTURE,
        "real_mul",
        &[1e-200, 1e-200],
        "underflow",
    ),
    (
        "discarded_mul_overflow",
        FIXTURE,
        "mul_discarded",
        &[1e200, 1e200],
        "overflow",
    ),
    (
        "div_by_zero",
        FIXTURE,
        "real_div",
        &[1.0, 0.0],
        "zero_divide",
    ),
    (
        "div_by_negative_zero",
        FIXTURE,
        "real_div",
        &[1.0, -0.0],
        "zero_divide",
    ),
    (
        "div_overflow",
        FIXTURE,
        "real_div",
        &[1e300, 1e-300],
        "overflow",
    ),
    (
        "div_underflow",
        FIXTURE,
        "real_div",
        &[1e-300, 1e300],
        "underflow",
    ),
    (
        "power_zero_divide",
        FIXTURE,
        "real_power",
        &[0.0, -1.0],
        "zero_divide",
    ),
    (
        "power_complex_result",
        FIXTURE,
        "real_power",
        &[-8.0, 0.5],
        "complex_result",
    ),
    (
        "power_overflow",
        FIXTURE,
        "real_power",
        &[10.0, 400.0],
        "overflow",
    ),
    (
        "power_underflow",
        FIXTURE,
        "real_power",
        &[10.0, -400.0],
        "underflow",
    ),
    (
        "r2i_of_2_to_the_63",
        FIXTURE,
        "real_r2i",
        &[-LEAST_INT],
        "overflow",
    ),
    (
        "r2i_below_least_int",
        FIXTURE,
        "real_r2i",
        &[-9223372036854777856.0],
        "overflow",
    ),
    ("trunc_overflow", FIXTURE, "real_trunc", &[1e19], "overflow"),
    // These exact results are just outside the range but round onto Real_Max or Real_Min.
    (
        "add_overflow_onto_max",
        FIXTURE,
        "real_add",
        &[f64::MAX, 1.0],
        "overflow",
    ),
    (
        "add_overflow_smaller_first",
        FIXTURE,
        "real_add",
        &[1.0, f64::MAX],
        "overflow",
    ),
    (
        "add_overflow_below_max_operands",
        FIXTURE,
        "real_add",
        &[1.7976931348623155e308, 1.9958403095347203e292],
        "overflow",
    ),
    (
        "add_negative_overflow_onto_max",
        FIXTURE,
        "real_add",
        &[-f64::MAX, -1.0],
        "overflow",
    ),
    (
        "sub_overflow_onto_max",
        FIXTURE,
        "real_sub",
        &[-f64::MAX, 1.0],
        "overflow",
    ),
    (
        "mul_overflow_onto_max",
        FIXTURE,
        "real_mul",
        &[1.1, 1.6342664862384688e308],
        "overflow",
    ),
    (
        "mul_negative_overflow_onto_max",
        FIXTURE,
        "real_mul",
        &[-1.1, 1.6342664862384688e308],
        "overflow",
    ),
    (
        "mul_underflow_onto_min",
        FIXTURE,
        "real_mul",
        &[0.51, 4.362889918641571e-308],
        "underflow",
    ),
    (
        "mul_negative_underflow_onto_min",
        FIXTURE,
        "real_mul",
        &[-0.51, 4.362889918641571e-308],
        "underflow",
    ),
    // The exact product is halfway between Real_Min and the double below it.
    (
        "mul_underflow_tie_onto_min",
        FIXTURE,
        "real_mul",
        &[f64::MIN_POSITIVE, 0.9999999999999999],
        "underflow",
    ),
    (
        "div_underflow_onto_min",
        FIXTURE,
        "real_div",
        &[4.4501477170144023e-308, 2.0],
        "underflow",
    ),
    (
        "div_negative_underflow_onto_min",
        FIXTURE,
        "real_div",
        &[4.4501477170144023e-308, -2.0],
        "underflow",
    ),
    (
        "op_add_overflow",
        OPERATORS_FIXTURE,
        "op_add",
        &[f64::MAX, f64::MAX],
        "overflow",
    ),
    (
        "op_sub_underflow",
        OPERATORS_FIXTURE,
        "op_sub",
        &[3.0e-308, 2.5e-308],
        "underflow",
    ),
    (
        "op_mul_underflow",
        OPERATORS_FIXTURE,
        "op_mul",
        &[1e-200, 1e-200],
        "underflow",
    ),
    (
        "op_div_by_zero",
        OPERATORS_FIXTURE,
        "op_div",
        &[1.0, 0.0],
        "zero_divide",
    ),
    (
        "op_power_complex_result",
        OPERATORS_FIXTURE,
        "op_power",
        &[-8.0, 0.5],
        "complex_result",
    ),
];

const NO_SIGNALS: &[(&str, &str, &str, &[f64])] = &[
    (
        "add_to_real_min",
        FIXTURE,
        "real_add",
        &[f64::MIN_POSITIVE, 0.0],
    ),
    ("sub_to_zero", FIXTURE, "real_sub", &[1e-300, 1e-300]),
    ("mul_by_zero", FIXTURE, "real_mul", &[0.0, 1e-300]),
    ("div_zero", FIXTURE, "real_div", &[0.0, 1e300]),
    ("power_of_zero", FIXTURE, "real_power", &[0.0, 2.0]),
    (
        "power_negative_integral",
        FIXTURE,
        "real_power",
        &[-8.0, 3.0],
    ),
];

fn call_real_proc(
    engine: &ExecutionEngine,
    case: &str,
    name: &str,
    args: &[f64],
) -> (u32, [u64; TEST_SLOTS]) {
    // SAFETY: every real test proc takes one or two CLU reals (`f64`) and writes at most 1 slot.
    unsafe {
        match args {
            [a] => proc1_outcome::<f64>(engine, name)(*a),
            [a, b] => proc2_outcome::<f64, f64>(engine, name)(*a, *b),
            _ => panic!("{case} has {} arguments", args.len()),
        }
    }
}

#[test]
fn operations_signal_on_error() {
    for fixture in [FIXTURE, OPERATORS_FIXTURE] {
        with_fixture(fixture, |engine| {
            for (case, case_fixture, name, args, signal) in SIGNALS {
                if *case_fixture != fixture {
                    continue;
                }
                let (status, slots) = call_real_proc(engine, case, name, args);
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
                let (status, _) = call_real_proc(engine, case, name, args);
                assert_eq!(status, 0, "{case} should return normally");
            }
        });
    }
}

#[test]
fn caught_and_unhandled_real_signals() {
    with_fixture("test_inputs/good/builtin_inline_signals.clu", |engine| {
        // SAFETY: each proc's parameters match the fixture's signature and write at most 1 slot.
        unsafe {
            let safe_real_div = binary(engine, "safe_real_div");
            assert_eq!(safe_real_div(6.0, 2.0), 3.0);
            assert_eq!(safe_real_div(1.0, 0.0), 0.0);

            let unhandled_real_pow = proc2_outcome::<f64, f64>(engine, "unhandled_real_pow");
            let (status, slots) = unhandled_real_pow(2.0, 3.0);
            assert_eq!(status, 0);
            assert_eq!(f64::from_bits(slots[0]), 8.0);
            let (status, slots) = unhandled_real_pow(-1.0, 0.5);
            assert_eq!(status, 1);
            assert_eq!(
                string_bytes(slots[0]),
                b"unhandled exception: complex_result"
            );
        }
    });
}

#[test]
fn negation_flips_the_sign_of_every_real() {
    let fixture = read_sibling_fixture(file!(), "test_inputs/good/real_negation.clu");
    with_jit(&fixture, |engine| {
        // SAFETY: each proc in real_negation.clu takes zero or one CLU real (f64) and returns one.
        unsafe {
            let real = |name| {
                let function = proc1::<f64>(engine, name);
                move |x| f64::from_bits(function(x))
            };
            let neg = real("neg");
            let literal = proc0(engine, "literal");
            let inv_square = real("inv_square");
            let double_neg = real("double_neg");

            assert_eq!(neg(1.5), -1.5);
            assert_eq!(neg(-3.25), 3.25);
            assert_eq!(neg(0.0).to_bits(), (-0.0_f64).to_bits());
            assert_eq!(neg(-0.0).to_bits(), 0.0_f64.to_bits());
            assert_eq!(neg(f64::MAX), f64::MIN);
            assert_eq!(neg(f64::MIN), f64::MAX);
            assert_eq!(
                neg(f64::from_bits(1)).to_bits(),
                (-f64::from_bits(1)).to_bits()
            );
            assert_eq!(neg(f64::INFINITY), f64::NEG_INFINITY);
            assert_eq!(f64::from_bits(literal()), -2.0);
            assert_eq!(inv_square(2.0), 0.25);
            assert_eq!(inv_square(-4.0), 0.0625);
            assert_eq!(double_neg(2.5), 2.5);
        }
    });
}
