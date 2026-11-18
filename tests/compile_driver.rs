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
        let result = compile(
            dir,
            explicit,
            &["main.clu", "helper.clu", "--emit-assembly"],
        );
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        for file in ["main.clu.o", "helper.clu.o", "main.clu.s", "helper.clu.s"] {
            assert!(fs::metadata(dir.join(file)).unwrap().len() > 0);
            fs::remove_file(dir.join(file)).unwrap();
        }
        assert!(!dir.join("a.out").exists());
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
