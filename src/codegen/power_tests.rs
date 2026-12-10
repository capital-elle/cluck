//! Run the `**` fixtures, since the IR snapshots can't show that the loop computes the right
//! numbers.
//!
//! Negative int exponents and overflow signal `negative_exponent` and `overflow`; those cases are
//! checked in `int_ops_tests`.

use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;

use super::{CodeGen, CodeGenContext};
use crate::back_end::setup_target;
use crate::testing::utils::{analyze_str, jit_engine, proc0, proc1, proc2, read_sibling_fixture};

/// Compile a fixture, JIT it, and hand the engine to `run`.
fn with_engine(fixture: &str, run: impl FnOnce(&ExecutionEngine)) {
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

#[test]
fn int_power_matches_pow_when_the_result_fits() {
    with_engine("test_inputs/good/power_int.clu", |engine| {
        // SAFETY: raise takes two CLU ints (i64) and returns one.
        unsafe {
            let raise = proc2::<i64, i64>(engine, "raise");
            let raise = |base, exponent| raise(base, exponent) as i64;
            // Odd and even exponents, zero and one, and negative bases.
            for base in -4..=4_i64 {
                for exponent in 0..=70_u32 {
                    if let Some(expected) = base.checked_pow(exponent) {
                        let actual = raise(base, exponent.into());
                        assert_eq!(actual, expected, "{base} ** {exponent}");
                    }
                }
            }
            assert_eq!(raise(0, 0), 1, "the manual defines power(0, 0) as 1");
            // The last pass doesn't use the next square of the factor, which here would be 2^64
            // or larger, so these must not signal.
            assert_eq!(raise(2, 62), 1 << 62);
            assert_eq!(raise(-2, 63), i64::MIN);
            assert_eq!(raise(3, 39), 3_i64.pow(39));
            assert_eq!(raise(i64::MAX, 1), i64::MAX);
            // The most negative base, which an implementation that took the base's absolute
            // value would get wrong: i64::MIN has no positive counterpart.
            assert_eq!(raise(i64::MIN, 0), 1);
            assert_eq!(raise(i64::MIN, 1), i64::MIN);
            // Exponents wider than 32 bits, which an implementation that truncated the exponent
            // would treat as zero or negative.
            assert_eq!(raise(0, 1 << 32), 0);
            assert_eq!(raise(1, i64::MAX), 1);
            assert_eq!(raise(-1, i64::MAX), -1);
            assert_eq!(raise(-1, i64::MAX - 1), 1);
        }
    });
}

#[test]
fn int_power_composes_with_other_expressions() {
    with_engine("test_inputs/good/power_int.clu", |engine| {
        // SAFETY: each proc has the signature it is looked up with. CLU ints are i64.
        unsafe {
            let tower = proc0(engine, "tower");
            let int = |name| {
                let function = proc1::<i64>(engine, name);
                move |n| function(n) as i64
            };
            let cube = int("cube");
            let nested_exponent = int("nested_exponent");
            let sum_of_squares = int("sum_of_squares");
            // 2 ** (3 ** 2). Grouping to the left would give (2 ** 3) ** 2 = 64.
            assert_eq!(tower() as i64, 512);
            assert_eq!(cube(-3), -27);
            assert_eq!(nested_exponent(0), 16);
            assert_eq!(nested_exponent(3), 128);
            assert_eq!(sum_of_squares(0), 0);
            assert_eq!(sum_of_squares(4), 14);
        }
    });
}

#[test]
fn real_power_is_exact_for_exact_cases() {
    with_engine("test_inputs/good/power_real.clu", |engine| {
        // SAFETY: each proc has the signature it is looked up with.
        unsafe {
            let real = |name| {
                let function = proc1::<f64>(engine, name);
                move |x| f64::from_bits(function(x))
            };
            let square = real("square");
            let root = real("root");
            let tower = proc0(engine, "tower");
            assert_eq!(square(1.5), 2.25);
            assert_eq!(square(-3.0), 9.0);
            assert_eq!(root(9.0), 3.0);
            // 2.0 ** (3.0 ** 2.0). Grouping to the left would give 64.0.
            assert_eq!(f64::from_bits(tower()), 512.0);
        }
    });
}
