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
