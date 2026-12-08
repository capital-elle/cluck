//! Run the real operations, since the IR snapshots can't show that they compute the right
//! numbers or abort when they should.
//!
//! An abort kills the process, so each abort case runs in a child copy of this test binary, as
//! in `int_ops_tests`.

use std::os::unix::process::ExitStatusExt;
use std::process::Command;

use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;

use super::{CodeGen, CodeGenContext};
use crate::back_end::setup_target;
use crate::testing::utils::{
    analyze_str, jit_engine, proc0, proc1, proc2, read_sibling_fixture, with_jit,
};

const FIXTURE: &str = "test_inputs/good/real_operations.clu";
const OPERATORS_FIXTURE: &str = "test_inputs/good/real_operators.clu";
const ABORT_CASE: &str = "CLUCK_REAL_ABORT_CASE";

/// The signal that `llvm.trap` raises: `ud2` on x86-64 raises SIGILL, and `brk` on AArch64
/// raises SIGTRAP.
#[cfg(not(target_arch = "aarch64"))]
const TRAP_SIGNAL: i32 = 4;
#[cfg(target_arch = "aarch64")]
const TRAP_SIGNAL: i32 = 5;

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

fn unary<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(f64) -> f64 + 'a {
    // SAFETY: the fixture's unary real procs take one CLU real (f64) and return one.
    let function = unsafe { proc1::<f64>(engine, name) };
    move |a| f64::from_bits(function(a))
}

fn binary<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(f64, f64) -> f64 + 'a {
    // SAFETY: the fixture's binary real procs take two CLU reals (f64) and return one.
    let function = unsafe { proc2::<f64, f64>(engine, name) };
    move |a, b| f64::from_bits(function(a, b))
}

fn to_int<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn(f64) -> i64 + 'a {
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

/// Each case's name, its fixture, the proc it calls, and the arguments.
type Case = (&'static str, &'static str, &'static str, &'static [f64]);

const ABORTS: &[Case] = &[
    ("add_overflow", FIXTURE, "real_add", &[f64::MAX, f64::MAX]),
    ("add_underflow", FIXTURE, "real_add", &[3.0e-308, -2.5e-308]),
    ("sub_overflow", FIXTURE, "real_sub", &[-f64::MAX, f64::MAX]),
    ("mul_overflow", FIXTURE, "real_mul", &[1e200, -1e200]),
    (
        "mul_underflow_to_zero",
        FIXTURE,
        "real_mul",
        &[1e-200, 1e-200],
    ),
    (
        "discarded_mul_overflow",
        FIXTURE,
        "mul_discarded",
        &[1e200, 1e200],
    ),
    ("div_by_zero", FIXTURE, "real_div", &[1.0, 0.0]),
    ("div_by_negative_zero", FIXTURE, "real_div", &[1.0, -0.0]),
    ("div_overflow", FIXTURE, "real_div", &[1e300, 1e-300]),
    ("div_underflow", FIXTURE, "real_div", &[1e-300, 1e300]),
    ("power_zero_divide", FIXTURE, "real_power", &[0.0, -1.0]),
    ("power_complex_result", FIXTURE, "real_power", &[-8.0, 0.5]),
    ("power_overflow", FIXTURE, "real_power", &[10.0, 400.0]),
    ("power_underflow", FIXTURE, "real_power", &[10.0, -400.0]),
    ("r2i_of_2_to_the_63", FIXTURE, "real_r2i", &[-LEAST_INT]),
    (
        "r2i_below_least_int",
        FIXTURE,
        "real_r2i",
        &[-9223372036854777856.0],
    ),
    ("trunc_overflow", FIXTURE, "real_trunc", &[1e19]),
    // These exact results are just outside the range but round onto Real_Max or Real_Min.
    (
        "add_overflow_onto_max",
        FIXTURE,
        "real_add",
        &[f64::MAX, 1.0],
    ),
    (
        "add_overflow_smaller_first",
        FIXTURE,
        "real_add",
        &[1.0, f64::MAX],
    ),
    (
        "add_overflow_below_max_operands",
        FIXTURE,
        "real_add",
        &[1.7976931348623155e308, 1.9958403095347203e292],
    ),
    (
        "add_negative_overflow_onto_max",
        FIXTURE,
        "real_add",
        &[-f64::MAX, -1.0],
    ),
    (
        "sub_overflow_onto_max",
        FIXTURE,
        "real_sub",
        &[-f64::MAX, 1.0],
    ),
    (
        "mul_overflow_onto_max",
        FIXTURE,
        "real_mul",
        &[1.1, 1.6342664862384688e308],
    ),
    (
        "mul_negative_overflow_onto_max",
        FIXTURE,
        "real_mul",
        &[-1.1, 1.6342664862384688e308],
    ),
    (
        "mul_underflow_onto_min",
        FIXTURE,
        "real_mul",
        &[0.51, 4.362889918641571e-308],
    ),
    (
        "mul_negative_underflow_onto_min",
        FIXTURE,
        "real_mul",
        &[-0.51, 4.362889918641571e-308],
    ),
    // The exact product is halfway between Real_Min and the double below it.
    (
        "mul_underflow_tie_onto_min",
        FIXTURE,
        "real_mul",
        &[f64::MIN_POSITIVE, 0.9999999999999999],
    ),
    (
        "div_underflow_onto_min",
        FIXTURE,
        "real_div",
        &[4.4501477170144023e-308, 2.0],
    ),
    (
        "div_negative_underflow_onto_min",
        FIXTURE,
        "real_div",
        &[4.4501477170144023e-308, -2.0],
    ),
    (
        "op_add_overflow",
        OPERATORS_FIXTURE,
        "op_add",
        &[f64::MAX, f64::MAX],
    ),
    (
        "op_sub_underflow",
        OPERATORS_FIXTURE,
        "op_sub",
        &[3.0e-308, 2.5e-308],
    ),
    (
        "op_mul_underflow",
        OPERATORS_FIXTURE,
        "op_mul",
        &[1e-200, 1e-200],
    ),
    ("op_div_by_zero", OPERATORS_FIXTURE, "op_div", &[1.0, 0.0]),
    (
        "op_power_complex_result",
        OPERATORS_FIXTURE,
        "op_power",
        &[-8.0, 0.5],
    ),
];

const NO_ABORTS: &[Case] = &[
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

fn run_case(case: &str) -> (std::process::ExitStatus, String) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "codegen::real_ops_tests::abort_case_child",
            "--test-threads=1",
        ])
        .env(ABORT_CASE, case)
        .output()
        .unwrap();
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status, printed)
}

#[test]
fn operations_abort_when_they_would_signal() {
    for (case, ..) in ABORTS {
        let (status, printed) = run_case(case);
        assert_eq!(
            status.signal(),
            Some(TRAP_SIGNAL),
            "{case} exited with {status}:\n{printed}"
        );
    }
    for (case, ..) in NO_ABORTS {
        let (status, printed) = run_case(case);
        assert!(status.success(), "{case} exited with {status}:\n{printed}");
    }
}

/// Run the case named by `ABORT_CASE`. Without it, as in a normal test run, this does nothing.
#[test]
fn abort_case_child() {
    let Ok(case) = std::env::var(ABORT_CASE) else {
        return;
    };
    let (_, fixture, name, args) = ABORTS
        .iter()
        .chain(NO_ABORTS)
        .find(|(name, ..)| *name == case)
        .unwrap_or_else(|| panic!("no case named {case}"));
    // A child that aborts never sees its result, so a conversion's int is read as a real here.
    with_fixture(fixture, |engine| match args {
        [a] => {
            unary(engine, name)(*a);
        }
        [a, b] => {
            binary(engine, name)(*a, *b);
        }
        _ => panic!("{case} has {} arguments", args.len()),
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
