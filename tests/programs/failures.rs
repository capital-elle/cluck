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
        (
            "a: array[int] := array[int]$fill(1, 2, 0)\n i: int := array[int]$fetch(a, 3)",
            "bounds",
        ),
        (
            "a: array[int] := array[int]$fill(1, 2, 0)\n a[3] := 42",
            "bounds",
        ),
        (
            "n: int := 2 - 3\n a: array[int] := array[int]$fill(1, n, 0)",
            "negative_size",
        ),
        (
            "a: array[int] := array[int]$[7]\n i: int := array[int]$remh(a)\n i := array[int]$remh(a)",
            "bounds",
        ),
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
         uint32_t CLU_v1_proc_liar$e90f8a0845e1bbf4(uint64_t *out) { out[0] = 5; return 7; }\n",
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

// Objects from before routine values became records use symbols without an ABI version.
#[cfg(unix)]
#[test]
fn objects_built_for_another_abi_version_fail_to_link() {
    for (stale, main, undefined) in [
        (
            "unsigned CLU_proc_helper(void *out) { return 0; }",
            "start_up = proc () helper() end start_up",
            "CLU_v1_proc_helper",
        ),
        (
            "void CLU_RT_init(void); int main(void) { CLU_RT_init(); return 0; }",
            "other = proc () end other",
            "CLU_RT_init",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        fs::write(dir.join("stale.c"), stale).unwrap();
        fs::write(dir.join("helper.spc"), "helper = proc () end helper").unwrap();
        fs::write(dir.join("main.clu"), main).unwrap();
        let compiled = Command::new("cc")
            .current_dir(dir)
            .args(["-c", "stale.c", "-o", "stale.o"])
            .status()
            .unwrap();
        assert!(compiled.success());
        let (built, _) = common::try_build_in(
            dir,
            &["main.clu", "helper.spc"],
            &["--library".as_ref(), "stale.o".as_ref()],
        );
        assert!(!built.status.success(), "{undefined} should be undefined");
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(stderr.contains(undefined), "{stderr}");
    }
}

#[cfg(unix)]
#[test]
fn an_unversioned_generic_reference_fails_to_link_against_a_v1_definition() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("choose.clu"),
        "choose = proc [t: type] (a,b:t) returns (t)
            where t has lt: proctype (t,t) returns (bool)
            if a < b then return (b) end
            return (a)
        end choose",
    )
    .unwrap();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc () returns (int) return (choose[int](1,42)) end start_up",
    )
    .unwrap();
    common::build_in(
        dir,
        &["main.clu", "choose.clu"],
        &["--emit-assembly".as_ref()],
    );

    // Simulate an unversioned caller's reference while keeping the generated signature fingerprint.
    let assembly = fs::read_to_string(dir.join("main.clu.s")).unwrap();
    let current = "CLU_v1_generic_choose$";
    let stale = "CLU_generic_choose$";
    assert!(assembly.contains(current), "{assembly}");
    fs::write(dir.join("stale.s"), assembly.replace(current, stale)).unwrap();
    let compiled = Command::new("cc")
        .current_dir(dir)
        .args(["-c", "stale.s", "-o", "stale.o"])
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let (built, _) = common::try_build_in(
        dir,
        &["choose.clu"],
        &["--library".as_ref(), "stale.o".as_ref()],
    );
    assert!(!built.status.success(), "{stale} should be undefined");
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(stderr.contains(stale), "{stderr}");
}

#[test]
fn uninitialized_arguments_fail_before_the_runtime_call() {
    for body in [
        "s: string return (int$parse(s))",
        "out: stream stream$putl(out, \"unexpected\") return (0)",
        "a: array[int] return (a[1])",
    ] {
        let output = common::build_and_run(&format!(
            "start_up = proc() returns (int)\n{body}\nend start_up"
        ));
        assert_eq!(output.status.code(), Some(1), "{body}");
        assert_eq!(
            output.stderr, b"failure: uninitialized variable\n",
            "{body}"
        );
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn only_evaluated_reads_of_unset_initializers_fail() {
    let result = super::build_and_run(
        r#"pair = proc(b: bool) returns (bool, int)
            return (b, 42)
        end pair
        start_up = proc() returns (int)
            a: bool := false cand a
            b: bool, n: int := pair(true cor b)
            if a cor ~b then return (1) end
            x: bool, y: int := pair(x)
                except when failure (s: string): stream$putl(stream$primary_output(), s) end
            return (y)
                except when failure (s: string): return (n) end
        end start_up"#,
    );
    assert_eq!(result, ("uninitialized variable\n".into(), Some(42)));
}

#[test]
fn a_failed_multiple_assignment_preserves_values_and_assignment_bits() {
    let result = super::build_and_run(
        r#"start_up = proc() returns (int)
            a: int := 42
            b, c: int
            a, b, c := 1, 2, c
                except when failure (*): end
            return (b)
                except when failure (*): return (a) end
        end start_up"#,
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn a_conditional_store_only_initializes_this_iteration() {
    let result = super::build_and_run(
        r#"start_up = proc() returns (int)
            i: int := 0
            while i < 2 do
                s: string
                if i = 0 then s := "first" end
                stream$putl(stream$primary_output(), s)
                    except when failure (why: string):
                        stream$putl(stream$primary_output(), why)
                    end
                i := i + 1
            end
            return (0)
        end start_up"#,
    );
    assert_eq!(result, ("first\nuninitialized variable\n".into(), Some(0)));
}

#[test]
fn a_stale_cluster_parameter_kind_fails_to_link_even_without_an_operation_call() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let cluster = "marker = cluster [n: int] is get
        rep = int
        get = proc () returns (int) return (1) end get
    end marker";
    fs::write(dir.join("marker.clu"), cluster).unwrap();
    let compiled = Command::new(env!("CARGO_BIN_EXE_cluck"))
        .current_dir(dir)
        .args(["compile", "marker.clu"])
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let build = |spec: &str, actual: &str| {
        fs::write(dir.join("marker.spc"), spec).unwrap();
        fs::write(
            dir.join("main.clu"),
            format!(
                "probe = proc [t: type] () end probe
                start_up = proc () probe[marker[{actual}]]() end start_up"
            ),
        )
        .unwrap();
        let (built, _) = common::try_build_in(
            dir,
            &["main.clu", "marker.spc"],
            &["--library".as_ref(), "marker.clu.o".as_ref()],
        );
        built
    };
    let matching = build(cluster, "1");
    assert!(
        matching.status.success(),
        "{}",
        String::from_utf8_lossy(&matching.stderr)
    );

    let built = build(&cluster.replace("n: int", "u: type"), "int");
    assert!(!built.status.success());
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(stderr.contains("CLU_v1_cluster_marker"), "{stderr}");
}

#[test]
fn arrays_require_a_representable_high_bound() {
    for expression in [
        "array[int]$create(min)",
        "array[int]$[min:]",
        "array[int]$[9223372036854775807: 1, 2]",
    ] {
        let output = common::build_and_run(&format!(
            "start_up = proc ()
                 min: int := -9223372036854775807 - 1
                 a: array[int] := {expression}
             end start_up\n"
        ));
        assert_eq!(
            output.stderr, b"failure: high bound overflow\n",
            "{expression}"
        );
        assert_eq!(output.status.code(), Some(1), "{expression}");
    }
}
