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
fn fetching_outside_the_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             a: array[int] := array[int]$fill(1, 2, 0)
             i: int := array[int]$fetch(a, 3)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("fetch: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn storing_outside_the_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             a: array[int] := array[int]$fill(1, 2, 0)
             a[3] := 42
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("store: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn fill_with_a_negative_size_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             n: int := 2 - 3
             a: array[int] := array[int]$fill(1, n, 0)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("fill: negative_size"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn removing_from_an_empty_array_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             a: array[int] := array[int]$[7]
             i: int := array[int]$remh(a)
             i := array[int]$remh(a)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("remh: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn the_exponent_of_zero_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             e: int := real$exponent(0.0)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("exponent: undefined"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn fetching_a_string_outside_its_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             s: string := \"abc\"
             c: char := s[4]
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("fetch: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn rest_outside_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             s: string := string$rest(\"ab\", 4)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("rest: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn substr_outside_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             s: string := string$substr(\"ab\", 0, 1)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("substr: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn substr_with_negative_size_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             s: string := string$substr(\"ab\", 1, -1)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("substr: negative_size"), "{stderr}");
    assert!(!output.status.success());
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
