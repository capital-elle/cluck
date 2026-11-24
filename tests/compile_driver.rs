mod common;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn compile(directory: &Path, explicit: bool, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cluck"));
    command.current_dir(directory);
    if explicit {
        command.arg("compile");
    }
    command.args(args).output().unwrap()
}

#[test]
fn compile_and_shorthand_emit_objects_without_linking() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc() returns (int)\nreturn (answer())\nend start_up\n",
    )
    .unwrap();
    fs::write(
        dir.join("helper.clu"),
        "answer = proc() returns (int)\nreturn (42)\nend answer\n",
    )
    .unwrap();
    for explicit in [true, false] {
        for assembly in [false, true] {
            let mut args = vec!["main.clu", "helper.clu"];
            if assembly {
                args.push("--emit-assembly");
            }
            let result = compile(dir, explicit, &args);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            for file in ["main.clu.o", "helper.clu.o"] {
                assert!(fs::metadata(dir.join(file)).unwrap().len() > 0);
                fs::remove_file(dir.join(file)).unwrap();
            }
            for file in ["main.clu.s", "helper.clu.s"] {
                assert_eq!(dir.join(file).exists(), assembly, "{file}");
                if assembly {
                    assert!(fs::metadata(dir.join(file)).unwrap().len() > 0);
                    fs::remove_file(dir.join(file)).unwrap();
                }
            }
            assert!(!dir.join("a.out").exists());
        }
    }
}

#[test]
fn compile_accepts_no_write() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc() returns (int)\nreturn (0)\nend start_up\n",
    )
    .unwrap();
    let result = compile(dir, true, &["main.clu", "--no-write"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!dir.join("main.clu.o").exists());
}

#[test]
fn compile_and_shorthand_report_the_same_errors() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("bad.clu"),
        "start_up = proc() returns (int)\nreturn (missing)\nend start_up\n",
    )
    .unwrap();
    let explicit = compile(dir, true, &["bad.clu"]);
    let shorthand = compile(dir, false, &["bad.clu"]);
    assert!(!explicit.status.success());
    assert!(!shorthand.status.success());
    assert_eq!(explicit.stderr, shorthand.stderr);
    let stderr = String::from_utf8(explicit.stderr).unwrap();
    insta::assert_snapshot!(stderr, @"Error processing module bad.clu: semantic error: undefined symbol 'missing' at line 2, columns 9-16");
    assert!(!dir.join("bad.clu.o").exists());
}

#[test]
fn compile_rejects_a_start_up_with_several_results() {
    for (returns, values) in [("int, int", "0, 1"), ("int, int, int", "0, 1, 2")] {
        for flags in [&[][..], &["--no-write"], &["--emit-assembly"]] {
            let directory = tempfile::tempdir().unwrap();
            let dir = directory.path();
            fs::write(
                dir.join("main.clu"),
                format!("start_up = proc() returns ({returns})\nreturn ({values})\nend start_up\n"),
            )
            .unwrap();
            let result = compile(dir, true, &[&["main.clu"][..], flags].concat());
            assert!(!result.status.success(), "{returns} {flags:?}");
            assert!(!dir.join("main.clu.o").exists());
            assert!(!dir.join("main.clu.s").exists());
            let count = returns.split(',').count();
            assert_eq!(
                String::from_utf8(result.stderr).unwrap(),
                format!(
                    "Error processing module main.clu: code generation error: start_up returns \
                     {count} values; expected at most one result for the process exit status\n"
                ),
                "{flags:?}"
            );
        }
    }
}

#[test]
fn compile_rejects_start_up_with_non_int_return() {
    for flags in [&[][..], &["--no-write"], &["--emit-assembly"]] {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        fs::write(
            dir.join("main.clu"),
            "start_up = proc() returns (string)\nreturn (\"hi\")\nend start_up\n",
        )
        .unwrap();
        let result = compile(dir, true, &[&["main.clu"][..], flags].concat());
        assert!(!result.status.success(), "{flags:?}");
        assert!(!dir.join("main.clu.o").exists());
        assert!(!dir.join("main.clu.s").exists());
        assert_eq!(
            String::from_utf8(result.stderr).unwrap(),
            "Error processing module main.clu: code generation error: start_up returns String; \
             expected Int or no result for the process exit status\n",
            "{flags:?}"
        );
    }
}

#[test]
fn compile_rejects_start_up_with_arguments() {
    for flags in [&[][..], &["--no-write"], &["--emit-assembly"]] {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        fs::write(
            dir.join("main.clu"),
            "start_up = proc(x: int) returns (int)\nreturn (x)\nend start_up\n",
        )
        .unwrap();
        let result = compile(dir, true, &[&["main.clu"][..], flags].concat());
        assert!(!result.status.success(), "{flags:?}");
        assert!(!dir.join("main.clu.o").exists());
        assert!(!dir.join("main.clu.s").exists());
        assert_eq!(
            String::from_utf8(result.stderr).unwrap(),
            "Error processing module main.clu: code generation error: start_up takes 1 argument; \
             expected no arguments for the program entry point\n",
            "{flags:?}"
        );
    }
}

fn build_and_run_exit_code(src: &str) -> Option<i32> {
    common::build_and_run(src).status.code()
}

#[test]
fn compiled_startup_returning_42_builds_and_exits_with_42() {
    let code = build_and_run_exit_code(
        "start_up = proc () returns (int)\n    return (42)\nend start_up\n",
    );
    assert_eq!(code, Some(42));
}

#[test]
fn compiled_startup_without_results_builds_and_exits_with_0() {
    let code = build_and_run_exit_code("start_up = proc ()\n    return\nend start_up\n");
    assert_eq!(code, Some(0));
}

#[test]
fn compiled_startup_without_results_or_return_exits_with_0() {
    let code = build_and_run_exit_code("start_up = proc()\n  foo: int := 4\nend start_up\n");
    assert_eq!(code, Some(0));
}

#[test]
fn compiled_empty_startup_exits_with_0() {
    let code = build_and_run_exit_code("start_up = proc()\nend start_up\n");
    assert_eq!(code, Some(0));
}

#[test]
fn compiled_call_to_empty_procedure_returns_to_caller() {
    let code = build_and_run_exit_code(
        "f = proc()\nend f\n\nstart_up = proc() returns (int)\n  f()\n  return (37)\nend start_up\n",
    );
    assert_eq!(code, Some(37));
}

#[test]
fn a_proc_named_after_a_c_library_function_does_not_replace_it() {
    // `**` on reals calls the C library's pow, which a CLU proc named pow must not replace.
    let code = build_and_run_exit_code(
        "pow = proc (x, y: real) returns (real)\n    return (0.0)\nend pow\n\n\
         start_up = proc () returns (int)\n\
             if pow(2.0, 3.0) ~= 0.0 then return (1) end\n\
             if 2.0 ** 3.0 ~= 8.0 then return (2) end\n\
             return (0)\n\
         end start_up\n",
    );
    assert_eq!(code, Some(0));
}
