//! End-to-end tests for `except` / `when` handlers linked against libcluck.

use crate::build_and_run;

#[test]
fn except_handler_prints_and_continues_after_handling_signal() {
    let (stdout, code) = build_and_run(
        "classify = proc (i: int) returns (int) signals (zero, negative(int))
             if i < 0 then
                 signal negative(-i)
             elseif i = 0 then
                 signal zero
             end
             return (i)
         end classify

         run_case = proc (i: int)
             po: stream := stream$primary_output()
             n: int := classify(i)
                 except
                     when negative (m: int):
                         stream$putl(po, \"negative: \" || int$unparse(m))
                         n := m
                     when zero:
                         stream$putl(po, \"zero\")
                         n := 0
                 end
             stream$putl(po, \"result: \" || int$unparse(n))
         end run_case

         start_up = proc () returns (int)
             run_case(7)
             run_case(-5)
             run_case(0)
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        "result: 7\nnegative: 5\nresult: 5\nzero\nresult: 0\n"
    );
}
