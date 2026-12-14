//! The order operands are evaluated in, and where results land.

use super::build_and_run;

#[test]
fn arguments_to_an_output_operation_are_evaluated_once_from_left_to_right() {
    let (stdout, code) = build_and_run(
        "first = proc() returns (stream)
             out: stream := stream$primary_output()
             stream$puts(out, \"<first>\")
             return (out)
         end first

         second = proc() returns (string)
             stream$puts(stream$primary_output(), \"<second>\")
             return (\"done\")
         end second

         start_up = proc() returns (int)
             stream$putl(first(), second())
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "<first><second>done\n");
    assert_eq!(code, Some(0));
}

#[test]
fn operators_evaluate_operands_once_left_to_right_and_short_circuit() {
    let (stdout, code) = build_and_run(
        "log_int = proc (title: string, v: int) returns (int)
             stream$putl(stream$primary_output(), title)
             return (v)
         end log_int

         log_str = proc (title, v: string) returns (string)
             stream$putl(stream$primary_output(), title)
             return (v)
         end log_str

         log_bool = proc (title: string, v: bool) returns (bool)
             stream$putl(stream$primary_output(), title)
             return (v)
         end log_bool

         bool_str = proc (b: bool) returns (string)
             if b then
                 return (\"true\")
             end
             return (\"false\")
         end bool_str

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             sum: int := log_int(\"L1\", 2) + log_int(\"R1\", 3)
             stream$putl(out, int$unparse(sum))
             nlt: bool := log_int(\"L2\", 4) ~< log_int(\"R2\", 4)
             stream$putl(out, bool_str(nlt))
             neq: bool := log_str(\"L3\", \"hi\") || log_str(\"R3\", \"!\") ~= log_str(\"R4\", \"bye\")
             stream$putl(out, bool_str(neq))
             cand_res: bool := log_bool(\"C1\", false) cand log_bool(\"C2\", true)
             stream$putl(out, bool_str(cand_res))
             cand_eval: bool := log_bool(\"C3\", true) cand log_bool(\"C4\", false)
             stream$putl(out, bool_str(cand_eval))
             cor_res: bool := log_bool(\"O1\", true) cor log_bool(\"O2\", false)
             stream$putl(out, bool_str(cor_res))
             cor_eval: bool := log_bool(\"O3\", false) cor log_bool(\"O4\", true)
             stream$putl(out, bool_str(cor_eval))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "L1\nR1\n5\nL2\nR2\ntrue\nL3\nR3\nR4\ntrue\nC1\nfalse\nC3\nC4\nfalse\nO1\ntrue\nO3\nO4\ntrue\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn multiple_assignment_unpacks_call_results_and_swaps_values() {
    let (stdout, code) = build_and_run(
        "divmod = proc (a, b: int) returns (int, int)
             return (a / b, a // b)
         end divmod

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             q, r: int
             q, r := divmod(17, 5)
             q, r := r, q

             a, b, c: int
             a, b, c := q, r, q + r
             a, b, c := b, c, a

             stream$puts(out, int$unparse(a))
             stream$puts(out, \",\")
             stream$puts(out, int$unparse(b))
             stream$puts(out, \",\")
             stream$putl(out, int$unparse(c))
             return (a * 10 + c)
         end start_up\n",
    );
    assert_eq!(stdout, "3,5,2\n");
    assert_eq!(code, Some(32));
}

#[test]
fn declarations_initialized_from_a_call_receive_its_results_in_order() {
    let (stdout, code) = build_and_run(
        "divmod = proc (a, b: int) returns (int, int)
             return (a / b, a // b)
         end divmod

         describe = proc (n: int) returns (string, int, bool)
             return (int$unparse(n), n * n, n > 2)
         end describe

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             q, r: int := divmod(17, 5)
             i: int := 1
             while i <= 3 do
                 s: string, square: int, big: bool := describe(i)
                 stream$puts(out, s)
                 stream$puts(out, \"=\")
                 stream$puts(out, int$unparse(square))
                 if big then
                     stream$puts(out, \"!\")
                 end
                 stream$puts(out, \" \")
                 i := i + 1
             end
             stream$puts(out, int$unparse(q))
             stream$puts(out, \",\")
             stream$putl(out, int$unparse(r))
             return (q * 10 + r)
         end start_up\n",
    );
    assert_eq!(stdout, "1=1 2=4 3=9! 3,2\n");
    assert_eq!(code, Some(32));
}
