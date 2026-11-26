mod common;

/// Build and run a program, check it wrote nothing to stderr, and return its stdout and exit code.
fn build_and_run(src: &str) -> (String, Option<i32>) {
    let output = common::build_and_run(src);
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        String::from_utf8(output.stdout).unwrap(),
        output.status.code(),
    )
}

#[test]
fn prints_strings_and_numbers_to_standard_output() {
    let (stdout, code) = build_and_run(
        "start_up = proc() returns (int)
             out: stream := stream$primary_output()
             stream$puts(out, \"6 * 7 = \")
             stream$putl(out, int$unparse(6 * 7))
             stream$putl(out, \"\")
             stream$puts(out, \"no newline\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "6 * 7 = 42\n\nno newline");
    assert_eq!(code, Some(0));
}

#[test]
fn output_from_loops_and_procedures_appears_in_execution_order() {
    let (stdout, code) = build_and_run(
        "count = proc(out: stream, n: int)
             i: int := 1
             while i <= n do
                 stream$puts(out, int$unparse(i))
                 if i < n then
                     stream$puts(out, \",\")
                 end
                 i := i + 1
             end
             stream$putl(out, \"\")
         end count

         start_up = proc() returns (int)
             count(stream$primary_output(), 3)
             count(stream$primary_output(), 0)
             stream$putl(stream$primary_output(), int$unparse(-12))
             return (7)
         end start_up\n",
    );
    assert_eq!(stdout, "1,2,3\n\n-12\n");
    assert_eq!(code, Some(7));
}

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
