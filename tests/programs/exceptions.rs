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
             title: string := \"init\"
             return (may_signal(fail))
                 except
                     others (s: string):
                         title := s
                 end
             a: int, b: string := two_results(41)
             return (title || \":\" || int$unparse(a) || \":\" || b)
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

#[test]
fn exit_from_search_loop_and_zero_value_exit() {
    let (stdout, code) = build_and_run(
        "search = proc (limit: int, target: int)
             po: stream := stream$primary_output()
             res: string := \"none\"
             i: int := 0
             begin
                 while i < limit do
                     if i = target then
                         exit found(i)
                     end
                     i := i + 1
                 end
             end except
                 when found (v: int):
                     res := \"found:\" || int$unparse(v)
             end
             stream$putl(po, res)
         end search

         run_done = proc ()
             po: stream := stream$primary_output()
             begin
                 exit done
             end except
                 when done:
                     stream$putl(po, \"done\")
             end
             stream$putl(po, \"after done\")
         end run_done

         start_up = proc () returns (int)
             search(5, 3)
             search(5, 9)
             run_done()
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "found:3\nnone\ndone\nafter done\n");
}

#[test]
fn exit_composition_outer_handler_name_list_and_failure() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             po: stream := stream$primary_output()
             begin
                 begin
                     exit trigger
                 end except
                     when trigger:
                         exit title(\"from inner handler\")
                     when title (s: string):
                         stream$putl(po, \"wrong inner: \" || s)
                 end
             end except
                 when title (s: string):
                     stream$putl(po, \"outer: \" || s)
             end

             begin
                 exit b(2)
             end except
                 when a, b (n: int):
                     stream$putl(po, \"ab:\" || int$unparse(n))
             end

             begin
                 exit failure(\"x\")
             end except
                 when failure (s: string):
                     stream$putl(po, s)
             end
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "outer: from inner handler\nab:2\nx\n");
}

#[test]
fn exit_evaluates_values_left_to_right_and_handles_exceptions_in_values() {
    let (stdout, code) = build_and_run(
        "f = proc (n: int) returns (int)
             po: stream := stream$primary_output()
             stream$putl(po, \"eval:\" || int$unparse(n))
             return (n)
         end f

         g = proc () returns (int) signals (oops)
             signal oops
         end g

         start_up = proc () returns (int)
             po: stream := stream$primary_output()
             begin
                 exit pair(f(1), f(2))
             end except
                 when pair (a: int, b: int):
                     stream$putl(po, \"pair:\" || int$unparse(a) || \",\" || int$unparse(b))
             end

             begin
                 exit found(g())
             end except
                 when oops:
                     stream$putl(po, \"oops\")
                 when found (v: int):
                     stream$putl(po, \"found:\" || int$unparse(v))
             end
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "eval:1\neval:2\npair:1,2\noops\n");
}

#[test]
fn runtime_int_real_and_string_signals_are_caught_by_when() {
    let (stdout, code) = build_and_run(
        "parse_int = proc (s: string)
             po: stream := stream$primary_output()
             n: int := int$parse(s)
                 except
                     when bad_format:
                         stream$putl(po, \"int$parse:bad_format\")
                     when overflow:
                         stream$putl(po, \"int$parse:overflow\")
                 end
         end parse_int

         parse_real = proc (s: string)
             po: stream := stream$primary_output()
             r: real := real$parse(s)
                 except
                     when bad_format:
                         stream$putl(po, \"real$parse:bad_format\")
                     when overflow:
                         stream$putl(po, \"real$parse:overflow\")
                     when underflow:
                         stream$putl(po, \"real$parse:underflow\")
                 end
         end parse_real

         check_substr = proc (s: string, i: int, len: int)
             po: stream := stream$primary_output()
             sub: string := string$substr(s, i, len)
                 except
                     when bounds:
                         stream$putl(po, \"string$substr:bounds\")
                     when negative_size:
                         stream$putl(po, \"string$substr:negative_size\")
                 end
         end check_substr

         start_up = proc () returns (int)
             po: stream := stream$primary_output()
             parse_int(\"x\")
             parse_int(\"99999999999999999999\")
             parse_real(\"x\")
             parse_real(\"1e400\")
             parse_real(\"1e-400\")
             e: int := real$exponent(0.0)
                 except when undefined:
                     stream$putl(po, \"real$exponent:undefined\")
                 end
             c: char := string$fetch(\"ab\", 3)
                 except when bounds:
                     stream$putl(po, \"string$fetch:bounds\")
                 end
             r: string := string$rest(\"ab\", 4)
                 except when bounds:
                     stream$putl(po, \"string$rest:bounds\")
                 end
             check_substr(\"ab\", 0, 1)
             check_substr(\"ab\", 1, -1)
             check_substr(\"ab\", 0, -1)
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        "int$parse:bad_format\n\
         int$parse:overflow\n\
         real$parse:bad_format\n\
         real$parse:overflow\n\
         real$parse:underflow\n\
         real$exponent:undefined\n\
         string$fetch:bounds\n\
         string$rest:bounds\n\
         string$substr:bounds\n\
         string$substr:negative_size\n\
         string$substr:bounds\n"
    );
}

#[test]
fn runtime_array_and_sequence_signals_are_caught_by_when() {
    let (stdout, code) = build_and_run(
        "check_trim = proc (a: array[int], low: int, size: int)
             po: stream := stream$primary_output()
             array[int]$trim(a, low, size)
                 except
                     when bounds:
                         stream$putl(po, \"array$trim:bounds\")
                     when negative_size:
                         stream$putl(po, \"array$trim:negative_size\")
                 end
         end check_trim

         check_subseq = proc (q: sequence[int], idx: int, count: int)
             po: stream := stream$primary_output()
             sub: sequence[int] := sequence[int]$subseq(q, idx, count)
                 except
                     when bounds:
                         stream$putl(po, \"sequence$subseq:bounds\")
                     when negative_size:
                         stream$putl(po, \"sequence$subseq:negative_size\")
                 end
         end check_subseq

         start_up = proc () returns (int)
             po: stream := stream$primary_output()
             a: array[int] := array[int]$[10, 20]
             ea: array[int] := array[int]$new()
             q: sequence[int] := sequence[int]$[10, 20]
             eq: sequence[int] := sequence[int]$new()

             bad_a: array[int] := array[int]$fill(1, -1, 0)
                 except when negative_size:
                     stream$putl(po, \"array$fill:negative_size\")
                 end
             x: int := array[int]$fetch(a, 3)
                 except when bounds:
                     stream$putl(po, \"array$fetch:bounds\")
                 end
             x := a[3]
                 except when bounds:
                     stream$putl(po, \"a[3]:bounds\")
                 end
             array[int]$store(a, 3, 9)
                 except when bounds:
                     stream$putl(po, \"array$store:bounds\")
                 end
             a[3] := 9
                 except when bounds:
                     stream$putl(po, \"a[3]:=:bounds\")
                 end
             x := array[int]$bottom(ea)
                 except when bounds:
                     stream$putl(po, \"array$bottom:bounds\")
                 end
             x := array[int]$top(ea)
                 except when bounds:
                     stream$putl(po, \"array$top:bounds\")
                 end
             x := array[int]$remh(ea)
                 except when bounds:
                     stream$putl(po, \"array$remh:bounds\")
                 end
             x := array[int]$reml(ea)
                 except when bounds:
                     stream$putl(po, \"array$reml:bounds\")
                 end
             check_trim(a, 0, 1)
             check_trim(a, 1, -1)
             check_trim(a, 0, -1)

             bad_q: sequence[int] := sequence[int]$fill(-1, 0)
                 except when negative_size:
                     stream$putl(po, \"sequence$fill:negative_size\")
                 end
             x := sequence[int]$fetch(q, 3)
                 except when bounds:
                     stream$putl(po, \"sequence$fetch:bounds\")
                 end
             x := q[3]
                 except when bounds:
                     stream$putl(po, \"q[3]:bounds\")
                 end
             x := sequence[int]$bottom(eq)
                 except when bounds:
                     stream$putl(po, \"sequence$bottom:bounds\")
                 end
             x := sequence[int]$top(eq)
                 except when bounds:
                     stream$putl(po, \"sequence$top:bounds\")
                 end
             r: sequence[int] := sequence[int]$replace(q, 3, 9)
                 except when bounds:
                     stream$putl(po, \"sequence$replace:bounds\")
                 end
             r := sequence[int]$remh(eq)
                 except when bounds:
                     stream$putl(po, \"sequence$remh:bounds\")
                 end
             r := sequence[int]$reml(eq)
                 except when bounds:
                     stream$putl(po, \"sequence$reml:bounds\")
                 end
             check_subseq(q, 0, 1)
             check_subseq(q, 1, -1)
             check_subseq(q, 0, -1)
             return (0)
         end start_up\n",
    );
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        "array$fill:negative_size\n\
         array$fetch:bounds\n\
         a[3]:bounds\n\
         array$store:bounds\n\
         a[3]:=:bounds\n\
         array$bottom:bounds\n\
         array$top:bounds\n\
         array$remh:bounds\n\
         array$reml:bounds\n\
         array$trim:bounds\n\
         array$trim:negative_size\n\
         array$trim:bounds\n\
         sequence$fill:negative_size\n\
         sequence$fetch:bounds\n\
         q[3]:bounds\n\
         sequence$bottom:bounds\n\
         sequence$top:bounds\n\
         sequence$replace:bounds\n\
         sequence$remh:bounds\n\
         sequence$reml:bounds\n\
         sequence$subseq:bounds\n\
         sequence$subseq:negative_size\n\
         sequence$subseq:bounds\n"
    );
}

#[test]
fn array_constructor_does_not_introduce_a_negative_size_signal() {
    let (stdout, code) = build_and_run(
        "check = proc (n: int) signals (negative_size(int))
             if n < 0 then signal negative_size(n) end
         end check

         start_up = proc () returns (int)
             begin
                 a: array[int] := array[int]$[0: -3]
                 check(a[0])
             end except when negative_size (n: int):
                 stream$putl(stream$primary_output(), int$unparse(n))
             end
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "-3\n");
    assert_eq!(code, Some(0));
}
