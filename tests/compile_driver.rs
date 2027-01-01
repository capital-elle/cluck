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
fn parse_only_runs_stop_before_semantic_checks() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "broken = proc(x: nosuch)\nend broken\n",
    )
    .unwrap();
    let result = compile(dir, true, &["--parse", "main.clu"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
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

#[test]
fn equate_files_are_shared_by_modules_and_emit_no_output() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("sizes.equ"), "base = 40\n").unwrap();
    fs::write(
        dir.join("types.equ"),
        "ai = array[int]\nanswer = base + 2\n",
    )
    .unwrap();
    fs::write(
        dir.join("helper.clu"),
        "wrap = proc() returns (ai)\nreturn (ai$[answer])\nend wrap\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc() returns (int)\nxs: ai := wrap()\nreturn (answer)\nend start_up\n",
    )
    .unwrap();
    let result = compile(
        dir,
        true,
        &[
            "sizes.equ",
            "main.clu",
            "types.equ",
            "helper.clu",
            "--emit-assembly",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for file in ["main.clu.o", "main.clu.s", "helper.clu.o", "helper.clu.s"] {
        assert!(dir.join(file).is_file(), "{file}");
    }
    for file in ["sizes.equ.o", "sizes.equ.s", "types.equ.o", "types.equ.s"] {
        assert!(!dir.join(file).exists(), "{file}");
    }

    let executable = common::build_in(
        dir,
        &["sizes.equ", "types.equ", "main.clu", "helper.clu"],
        &[],
    );
    let output = Command::new(executable).output().unwrap();
    assert_eq!(output.status.code(), Some(42));
}

#[test]
fn equate_file_errors_name_the_file_and_stop_the_build() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("bad.equ"), "limit = missing + 1\n").unwrap();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc() returns (int)\nreturn (limit)\nend start_up\n",
    )
    .unwrap();
    let result = compile(dir, true, &["bad.equ", "main.clu"]);
    assert!(!result.status.success());
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        "Error building library entry for bad.equ: \
         undefined symbol 'missing' at line 1, columns 9-16\n"
    );
    assert!(!dir.join("main.clu.o").exists());
}

#[test]
fn an_equate_file_that_fails_to_parse_stops_before_its_uses_are_checked() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("broken.equ"), "ai =\n").unwrap();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc() returns (ai)\nreturn (ai$[])\nend start_up\n",
    )
    .unwrap();
    let result = compile(dir, true, &["broken.equ", "main.clu"]);
    assert!(!result.status.success());
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        "Error processing broken.equ: parse error: unexpected end of file at line 1, columns 5-5\nStopped before type checking; there may be more errors.\n"
    );
}

#[test]
fn a_routine_used_as_a_type_does_not_import_errors_from_its_signature() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("caller.clu"),
        "item = later\np = proc (x: item) end p\n",
    )
    .unwrap();
    fs::write(
        dir.join("other.clu"),
        "later = proc (y: missing) end later\n",
    )
    .unwrap();

    let result = compile(dir, true, &["--no-write", "caller.clu", "other.clu"]);
    assert!(!result.status.success());
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        "Error building library entry for caller.clu: 'item' is not a type at line 2, columns 1-2\n\
         Error building library entry for other.clu: undefined symbol 'missing' at line 1, columns 1-6\n"
    );
}

#[test]
fn a_signature_constant_can_name_an_operation_from_a_later_file() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("read.clu"),
        "other = proc ()
        same = other = other
    end other
    read = proc (x: flag[same])
        same = cell[int]$get[1] = cell[int]$get[1]
    end read",
    )
    .unwrap();
    fs::write(
        dir.join("types.spc"),
        "flag = cluster [on: bool] is value
        rep = bool
        value = proc () returns (bool) return (on) end value
    end flag
    cell = cluster [t: type] is get
        rep = t
        get = proc [n:int] (x: cvt) returns (t) return (x) end get
    end cell",
    )
    .unwrap();
    let output = compile(dir, true, &["--no-write", "read.clu", "types.spc"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn spec_equates_apply_to_the_definitions_after_them() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("caller.clu"),
        "run = proc (c: counter) returns (int)
            for s: string in words() do end
            return (counter$get(c) + first())
        end run",
    )
    .unwrap();
    let spec = |first_returns: &str, later: &str| {
        let source = format!(
            "first = proc () returns ({first_returns}) end first
            word = string
            words = iter () yields (word) end words
            count = int
            {later}
            counter = cluster is get
                rep = count
                get = proc (c: cvt) returns (count) end get
            end counter"
        );
        fs::write(dir.join("types.spc"), source).unwrap();
        compile(dir, true, &["--semantic", "caller.clu", "types.spc"])
    };

    let accepted = spec("int", "");
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    let early_use = spec("word", "");
    assert!(!early_use.status.success());
    assert!(String::from_utf8_lossy(&early_use.stderr).contains("undefined symbol 'word'"));
    let broken_constant = spec("int", "broken = 1 / 0");
    assert!(!broken_constant.status.success());
    assert!(String::from_utf8_lossy(&broken_constant.stderr).contains("zero_divide"));
}

#[test]
fn where_checks_use_the_spec_even_when_it_follows_the_caller() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("max.spc"),
        "max = proc [t: type] (a, b: t) returns (t)
            where t has lt: proctype (t, t) returns (bool)
        end max",
    )
    .unwrap();
    let args = ["--semantic", "caller.clu", "max.spc"];
    let caller = dir.join("caller.clu");
    fs::write(&caller, "pick = proc () f = max[int] end pick").unwrap();
    assert!(compile(dir, true, &args).status.success());
    fs::write(&caller, "pick = proc () f = max[bool] end pick").unwrap();
    let rejected = compile(dir, true, &args);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("'max' requires 'Bool$lt'"));
}

#[test]
fn required_operation_dispatch_emits_an_object() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("max.clu"),
        include_str!("../src/semantic/test_inputs/good/where_max.clu"),
    )
    .unwrap();
    let result = compile(dir, true, &["max.clu"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(dir.join("max.clu.o").exists());
}

#[test]
fn broken_cluster_stops_registration_of_its_client() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("stack.clu"), "stack = cluster is create\nrep = int\ncreate = proc () returns (cvt)\nreturn (1 + )\nend create\nend stack\n").unwrap();
    fs::write(
        dir.join("client.clu"),
        "use_stack = proc (s: stack) end use_stack",
    )
    .unwrap();
    let result = compile(dir, true, &["stack.clu", "client.clu"]);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        "Error processing stack.clu: parse error: unexpected token ), expected expression at line 4, columns 13-14\nStopped before type checking; there may be more errors.\n"
    );
    assert!(!dir.join("client.clu.o").exists());
}

#[test]
fn syntax_error_limit_is_per_file() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("last.equ"), "x = ;").unwrap();
    for count in [19, 20, 21] {
        for (file, item) in [("demo.clu", "p = proc () end q\n"), ("demo.equ", "y = ;\n")] {
            fs::write(dir.join(file), item.repeat(count)).unwrap();
            for parse_only in [false, true] {
                let mut args = vec![file, "last.equ"];
                if parse_only {
                    args.push("--parse");
                }
                let result = compile(dir, true, &args);
                assert_eq!(result.status.code(), Some(1));
                let stderr = String::from_utf8(result.stderr).unwrap();
                let mut lines = stderr.lines();
                for line in 1..=count.min(20) {
                    let message = lines.next().unwrap();
                    assert!(
                        message.starts_with(&format!("Error processing {file}: parse error: "))
                    );
                    assert!(message.contains(&format!("at line {line},")));
                }
                if count >= 20 {
                    assert_eq!(
                        lines.next().unwrap(),
                        format!("{file}: stopped after 20 errors; there may be more.")
                    );
                }
                assert!(
                    lines
                        .next()
                        .unwrap()
                        .starts_with("Error processing last.equ: parse error: ")
                );
                if !parse_only {
                    assert_eq!(
                        lines.next(),
                        Some("Stopped before type checking; there may be more errors.")
                    );
                }
                assert_eq!(lines.next(), None);
            }
        }
    }
}

#[test]
fn compile_and_shorthand_use_the_last_optimization_level() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("sum.clu"),
        "sum = proc () returns (int)\n\
         total: int := 0\n\
         n: int := 1\n\
         while n <= 50 do\n\
         total := total + n\n\
         n := n + 1\n\
         end\n\
         return (total)\n\
         end sum\n",
    )
    .unwrap();
    for (explicit, flags, folded) in [
        (true, &[][..], true),
        (true, &["-O2", "-O0"], false),
        (false, &["-O0", "--opt-level=2"], true),
        (false, &["-O0"], false),
    ] {
        let args = [flags, &["--emit-assembly", "sum.clu"]].concat();
        let result = compile(dir, explicit, &args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let assembly = fs::read_to_string(dir.join("sum.clu.s")).unwrap();
        // Only an optimizer replaces the loop with its result.
        assert_eq!(assembly.contains("1275"), folded, "{args:?}: {assembly}");
    }
}

#[test]
fn build_applies_the_optimization_level_to_assembly_and_objects() {
    let source = "start_up = proc ()
            total: int := 0
            for i: int in int$from_to(1, 4) do
                total := total + i
            end
            stream$putl(stream$primary_output(), int$unparse(total))
         end start_up";
    let build = |flags: &[&str]| {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        fs::write(dir.join("sum.clu"), source).unwrap();
        let args = [flags, &["--emit-assembly", "sum.clu"]].concat();
        let program = common::build_in(dir, &args, &[]);
        let output = Command::new(program).output().unwrap();
        assert!(output.status.success(), "{flags:?}: {output:?}");
        assert_eq!(output.stdout, b"10\n", "{flags:?}");
        let assembly = fs::read_to_string(dir.join("sum.clu.s")).unwrap();
        let object = fs::read(dir.join("sum.clu.o")).unwrap();
        (assembly, object)
    };
    let (default_assembly, default_object) = build(&[]);
    assert!(!default_assembly.contains("_from_to"));
    let (assembly, object) = build(&["-O2"]);
    assert_eq!(assembly, default_assembly);
    assert_eq!(object, default_object);
    let (assembly, object) = build(&["-O0"]);
    assert!(assembly.contains("_from_to"), "{assembly}");
    assert!(assembly.contains(".for."), "{assembly}");
    assert_ne!(object, default_object);
    build(&["-O1"]);
    build(&["-O3"]);
}

#[test]
fn build_rejects_invalid_optimization_levels_before_compiling() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("main.clu"), "start_up = proc () end start_up").unwrap();
    for flags in [&["-O4", "-O2"][..], &["-Os"], &["-O02"], &["-O"]] {
        let result = Command::new(env!("CARGO_BIN_EXE_cluck"))
            .current_dir(dir)
            .args(["build", "main.clu"])
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{flags:?}");
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert!(stderr.contains("0, 1, 2, 3"), "{stderr}");
        assert!(!dir.join("main.clu.o").exists());
    }
}

#[test]
fn simple_builtin_iterators_are_inlined_into_loops() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("sum.clu"),
        "sum = proc (a: array[int], s: sequence[string]) returns (int)\n\
         total: int := 0\n\
         for i: int in array[int]$elements(a) do total := total + i end\n\
         for i: int in array[int]$indexes(a) do total := total + i end\n\
         for t: string in sequence[string]$elements(s) do total := total + string$size(t) end\n\
         for i: int in sequence[string]$indexes(s) do total := total + i end\n\
         for i: int in int$from_to(1, total) do total := total + i end\n\
         return (total)\n\
         end sum\n",
    )
    .unwrap();
    let result = compile(dir, true, &["--emit-assembly", "sum.clu"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let assembly = fs::read_to_string(dir.join("sum.clu.s")).unwrap();
    for iterator in ["_elements", "_indexes", "_from_to"] {
        assert!(!assembly.contains(iterator), "{iterator}: {assembly}");
    }
}
