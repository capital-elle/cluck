//! Run the control-flow fixtures, since an IR snapshot can't show which block a branch reaches.

use crate::testing::utils::{proc0, proc1, read_sibling_fixture, with_jit};

#[test]
fn control_flow_fixtures_return_the_expected_value() {
    let cases = [
        ("while_loop", 10),
        ("nested_while_loops", 6),
        ("while_body_returns", 5),
        ("break_continue", 16),
        ("nested_break_continue", 11),
        ("if_both_branches_leave_loop", 5),
        ("dead_code_after_break", 0),
        ("dead_code_after_return", 1),
        ("nested_if_returns", 2),
        ("begin_block_returns", 3),
        ("begin_block_in_loop", 8),
        ("factorial", 120),
        ("nth_fib", 55),
    ];
    for (fixture, expected) in cases {
        let src = read_sibling_fixture(file!(), format!("test_inputs/good/{fixture}.clu"));
        with_jit(&src, |engine| {
            // SAFETY: each fixture's start_up takes no arguments and returns one int.
            let start_up = unsafe { proc0(engine, "start_up") };
            assert_eq!(start_up() as i64, expected, "{fixture}");
        });
    }
}

#[test]
fn elseif_runs_only_the_first_branch_whose_condition_holds() {
    let src = "\
classify = proc (n: int) returns (int)
    result: int := 0
    if n < 0 then
        result := result + 1
    elseif n < 10 then
        result := result + 10
    elseif n < 100 then
        result := result + 100
    else
        result := result + 1000
    end
    return (result)
end classify";
    with_jit(src, |engine| {
        // SAFETY: classify takes one CLU int (i64) and returns one.
        let classify = unsafe { proc1::<i64>(engine, "classify") };
        assert_eq!(classify(-5), 1);
        assert_eq!(classify(5), 10);
        assert_eq!(classify(50), 100);
        assert_eq!(classify(500), 1000);
    });
}
