//! How a program stops when something goes wrong.

use std::fs;
use std::process::Command;

use crate::common;

#[test]
fn an_array_bound_overflow_is_a_failure_after_the_programs_output() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             stream$putl(stream$primary_output(), \"before\")
             a: array[char] := array[char]$fill(9223372036854775807, 2, 'x')
             return (0)
         end start_up\n",
    );
    assert_eq!(output.stdout, b"before\n");
    assert_eq!(output.stderr, b"failure: high bound overflow\n");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn a_signal_from_the_runtime_stops_the_program() {
    for (statements, signal) in [
        ("e: int := real$exponent(0.0)", "undefined"),
        ("s: string := \"abc\"\n c: char := s[4]", "bounds"),
        ("s: string := string$rest(\"ab\", 4)", "bounds"),
        ("s: string := string$substr(\"ab\", 0, 1)", "bounds"),
        ("s: string := string$substr(\"ab\", 1, -1)", "negative_size"),
    ] {
        let output = common::build_and_run(&format!(
            "start_up = proc () returns (int)\n {statements}\n return (0)\nend start_up\n"
        ));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            stderr,
            format!("failure: unhandled exception: {signal}\n"),
            "{statements}"
        );
        assert_eq!(output.status.code(), Some(1), "{statements}");
    }

    for (statements, signal) in [
        (
            "a: array[int] := array[int]$fill(1, 2, 0)\n i: int := array[int]$fetch(a, 3)",
            "fetch: bounds",
        ),
        (
            "a: array[int] := array[int]$fill(1, 2, 0)\n a[3] := 42",
            "store: bounds",
        ),
        (
            "n: int := 2 - 3\n a: array[int] := array[int]$fill(1, n, 0)",
            "fill: negative_size",
        ),
        (
            "a: array[int] := array[int]$[7]\n i: int := array[int]$remh(a)\n i := array[int]$remh(a)",
            "remh: bounds",
        ),
    ] {
        let output = common::build_and_run(&format!(
            "start_up = proc () returns (int)\n {statements}\n return (0)\nend start_up\n"
        ));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(signal), "{statements}: {stderr}");
        assert!(!output.status.success(), "{statements}");
    }
}

#[test]
fn an_uncaught_failure_is_printed_after_the_programs_output() {
    let output = common::build_and_run(
        "missing = proc () returns (int)\nend missing\n\n\
         start_up = proc () returns (int)\n\
             stream$puts(stream$primary_output(), \"before\")\n\
             return (missing())\n\
         end start_up\n",
    );
    assert_eq!(output.stdout, b"before");
    assert_eq!(output.stderr, b"failure: no return values\n");
    assert_eq!(output.status.code(), Some(1));
}

// start_up's own zero handler must not run: an exception that leaves a routine is either failure
// or was passed on by signal or resignal (§12.2).
#[test]
fn an_unhandled_exception_reaches_start_up_as_a_failure() {
    for (callee, expected) in [
        (
            "inner = proc () returns (int) signals (zero)\n\
                 signal zero\n\
             end inner\n\
             callee = proc () returns (int)\n\
                 return (inner())\n\
             end callee\n",
            "failure: unhandled exception: zero\n",
        ),
        (
            "inner = proc () returns (int) signals (zero)\n\
                 signal zero\n\
             end inner\n\
             callee = proc () returns (int) signals (zero)\n\
                 return (inner())\n\
             end callee\n",
            "failure: unhandled exception: zero\n",
        ),
        (
            "inner = proc () returns (int)\n\
                 signal failure(\"boom\")\n\
             end inner\n\
             callee = proc () returns (int)\n\
                 return (inner())\n\
             end callee\n",
            "failure: boom\n",
        ),
    ] {
        let output = common::build_and_run(&format!(
            "{callee}\n\
             start_up = proc () returns (int)\n\
                 n: int := callee()\n\
                     except when zero:\n\
                         stream$putl(stream$primary_output(), \"caught\")\n\
                     end\n\
                 return (0)\n\
             end start_up\n"
        ));
        assert_eq!(output.stdout, b"", "{callee}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            expected,
            "{callee}"
        );
        assert_eq!(output.status.code(), Some(1), "{callee}");
    }
}

#[test]
fn an_unhandled_builtin_signal_reaches_start_up_as_a_failure() {
    let output = common::build_and_run(
        "p = proc (y: int) returns (int) signals (zero_divide)\n\
             return (10 / y)\n\
         end p\n\n\
         start_up = proc () returns (int)\n\
             n: int := p(0)\n\
                 except when zero_divide:\n\
                     stream$putl(stream$primary_output(), \"caught\")\n\
                 end\n\
             return (0)\n\
         end start_up\n",
    );
    assert_eq!(output.stdout, b"");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "failure: unhandled exception: zero_divide\n"
    );
    assert_eq!(output.status.code(), Some(1));
}

// Writes to /dev/full always fail, so the output is lost when it is flushed at exit.
#[cfg(target_os = "linux")]
#[test]
fn output_lost_on_a_failed_stdout_exits_with_1() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc () returns (int)\n\
             stream$puts(stream$primary_output(), \"lost\")\n\
             return (0)\n\
         end start_up\n",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu"], &[]))
        .stdout(fs::File::create("/dev/full").unwrap())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "cluck: error writing to standard output\n"
    );
    assert_eq!(output.status.code(), Some(1));
}

// A callee that returns a status it can't signal is a compiler or runtime bug. CLU code can't
// produce one, so the callee here is C.
#[cfg(unix)]
#[test]
fn a_status_the_callee_cannot_return_aborts() {
    use std::os::unix::process::ExitStatusExt;
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("liar.spc"),
        "liar = proc () returns (int)\nend liar\n",
    )
    .unwrap();
    fs::write(
        dir.join("liar.c"),
        "#include <stdint.h>\n\
         uint32_t CLU_proc_liar(uint64_t *out) { out[0] = 5; return 7; }\n",
    )
    .unwrap();
    let compiled = Command::new("cc")
        .current_dir(dir)
        .args(["-c", "liar.c", "-o", "liar.o"])
        .status()
        .unwrap();
    assert!(compiled.success());
    fs::write(
        dir.join("main.clu"),
        "start_up = proc () returns (int)\n    return (liar())\nend start_up\n",
    )
    .unwrap();
    let executable = common::build_in(
        dir,
        &["main.clu", "liar.spc"],
        &["--library".as_ref(), "liar.o".as_ref()],
    );
    let output = Command::new(executable).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "cluck: internal error: invalid status 7\n"
    );
    assert_eq!(output.status.signal(), Some(6));
}
