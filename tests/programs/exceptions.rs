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

#[test]
fn except_when_star_and_others_handlers() {
    let (stdout, code) = build_and_run(
        "callee = proc (mode: int) returns (int) signals (alpha, beta(int, string))
             if mode = 1 then
                 signal alpha
             elseif mode = 2 then
                 signal beta(42, \"hi\")
             elseif mode = 3 then
                 signal failure(\"boom\")
             end
             return (mode)
         end callee

         test_when_and_others = proc (mode: int)
             po: stream := stream$primary_output()
             n: int := callee(mode)
                 except
                     when alpha:
                         stream$putl(po, \"when alpha\")
                         n := 10
                     others (name: string):
                         stream$putl(po, \"others: \" || name)
                         n := 20
                 end
             stream$putl(po, \"after: \" || int$unparse(n))
         end test_when_and_others

         test_star = proc (mode: int)
             po: stream := stream$primary_output()
             n: int := callee(mode)
                 except
                     when alpha, beta (*):
                         stream$putl(po, \"star\")
                         n := 99
                 end
             stream$putl(po, \"star_after: \" || int$unparse(n))
         end test_star

         test_shield = proc ()
             po: stream := stream$primary_output()
             begin
                 n: int := callee(1)
                     except
                         others:
                             stream$putl(po, \"inner others\")
                     end
             end except
                 when alpha:
                     stream$putl(po, \"outer alpha\")
             end
         end test_shield

         start_up = proc () returns (int)
             test_when_and_others(0)
             test_when_and_others(1)
             test_when_and_others(2)
             test_when_and_others(3)
             test_star(1)
             test_star(2)
             test_shield()
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        "after: 0\nwhen alpha\nafter: 10\nothers: beta\nafter: 20\nothers: failure\nafter: 20\nstar\nstar_after: 99\nstar\nstar_after: 99\ninner others\n"
    );
}

#[test]
fn non_terminating_others_reaches_after_except_when_attached_returns() {
    let (stdout, code) = build_and_run(
        "may_signal = proc (fail: bool) returns (string) signals (err(int))
             if fail then
                 signal err(7)
             end
             return (\"direct\")
         end may_signal

         two_results = proc (x: int) returns (int, string)
             return (x + 1, \"ok\")
         end two_results

         run_case = proc (fail: bool) returns (string)
             tag: string := \"init\"
             return (may_signal(fail))
                 except
                     others (s: string):
                         tag := s
                 end
             a: int, b: string := two_results(41)
             return (tag || \":\" || int$unparse(a) || \":\" || b)
         end run_case

         start_up = proc () returns (int)
             po: stream := stream$primary_output()
             stream$putl(po, run_case(false))
             stream$putl(po, run_case(true))
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "direct\nerr:42:ok\n");
}

#[test]
fn resignal_forwards_listed_exceptions_and_leaves_unlisted_to_outer_handler() {
    let (stdout, code) = build_and_run(
        "callee = proc (mode: int) returns (string) signals (alpha, beta(int, string))
             if mode = 1 then
                 signal beta(42, \"hi\")
             elseif mode = 2 then
                 signal failure(\"boom\")
             elseif mode = 3 then
                 signal alpha
             end
             return (\"ok\")
         end callee

         middle = proc (mode: int) returns (string) signals (beta(int, string))
             out: string := \"init\"
             begin
                 out := callee(mode) resignal beta, failure
             end except others (name: string):
                 out := \"outer:\" || name
             end
             return (out)
         end middle

         run_case = proc (mode: int)
             po: stream := stream$primary_output()
             res: string := middle(mode)
                 except
                     when beta (n: int, s: string):
                         res := \"beta:\" || int$unparse(n) || \":\" || s
                     when failure (msg: string):
                         res := \"failure:\" || msg
                 end
             stream$putl(po, res)
         end run_case

         start_up = proc () returns (int)
             run_case(0)
             run_case(1)
             run_case(2)
             run_case(3)
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "ok\nbeta:42:hi\nfailure:boom\nouter:alpha\n");
}
