use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::{common, stdout_and_exit_code};

pub(super) fn compile(dir: &Path, files: &[&str]) {
    let output = Command::new(env!("CARGO_BIN_EXE_cluck"))
        .current_dir(dir)
        .arg("compile")
        .args(files)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub(super) fn link(dir: &Path, objects: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cluck"))
        .current_dir(dir)
        .arg("link")
        .args(objects)
        .arg("--runtime-dir")
        .arg(common::runtime_dir())
        .output()
        .unwrap()
}

fn build(dir: &Path, spec: &str, caller: &str) -> (Output, PathBuf) {
    fs::write(dir.join("lib.spc"), spec).unwrap();
    fs::write(dir.join("main.clu"), caller).unwrap();
    common::try_build_in(
        dir,
        &["main.clu", "lib.spc"],
        &["--library".as_ref(), "lib.clu.o".as_ref()],
    )
}

pub(super) fn rejected(output: Output, symbol: &str) {
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "unexpectedly linked {symbol}");
    assert!(error.contains(symbol), "{error}");
}

#[test]
fn link_rejects_a_stale_result_type() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("answer.clu"),
        "answer = proc() returns (bool) return(true) end answer",
    )
    .unwrap();
    fs::write(
        dir.join("answer.spc"),
        "answer = proc() returns (int) end answer",
    )
    .unwrap();
    fs::write(
        dir.join("caller.clu"),
        "start_up = proc() returns (int) return(answer()) end start_up",
    )
    .unwrap();
    compile(dir, &["answer.clu"]);
    compile(dir, &["caller.clu", "answer.spc"]);
    let objects = ["caller.clu.o", "answer.clu.o"];
    rejected(link(dir, &objects), "CLU_v1_proc_answer");

    fs::write(
        dir.join("other.clu"),
        "answer = proc() returns (int) return(42) end answer",
    )
    .unwrap();
    compile(dir, &["other.clu"]);
    rejected(
        link(dir, &["caller.clu.o", "answer.clu.o", "other.clu.o"]),
        "CLU_v1_def_answer",
    );
}

#[test]
fn link_rejects_two_implementations_of_the_same_cluster() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("numbers.clu"),
        "
        box = cluster is make
            rep = int
            make = proc (n: int) returns (cvt) return (n) end make
        end box
        helper = proc () returns (box) return (box$make(5)) end helper
    ",
    )
    .unwrap();
    fs::write(
        dir.join("helper.spc"),
        "helper = proc () returns (box) end helper",
    )
    .unwrap();
    fs::write(
        dir.join("strings.clu"),
        "
        box = cluster is make, size
            rep = string
            make = proc (s: string) returns (cvt) return (s) end make
            size = proc (b: cvt) returns (int) return (string$size(b)) end size
        end box
        start_up = proc () returns (int) return (box$size(helper())) end start_up
    ",
    )
    .unwrap();
    compile(dir, &["numbers.clu"]);
    compile(dir, &["strings.clu", "helper.spc"]);
    rejected(
        link(dir, &["numbers.clu.o", "strings.clu.o"]),
        "CLU_v1_def_box",
    );
}

#[test]
fn build_checks_the_public_signature_of_each_reference() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("lib.clu"),
        "
        read = proc (flag: bool) returns (int) signals (empty, found(int))
            if flag then signal found(42) end
            return (0)
        end read
        items = iter () yields (int) yield (1) end items
        box = cluster is make, get
            rep = int
            make = proc (n: int) returns (cvt) return (n) end make
            get = proc (b: cvt) returns (int) return (hidden(b)) end get
            hidden = proc (x: int) returns (int) return (x) end hidden
        end box
    ",
    )
    .unwrap();
    compile(dir, &["lib.clu"]);
    let spec = "
        read = proc (b: bool) returns (int) signals (found(int), empty) end read
        items = iter () yields (int) end items
        box = cluster is make, get
            rep = string
            make = proc (i: int) returns (box) end make
            get = proc (x: box) returns (int) end get
        end box";
    let caller = "
        unwrap = proc [t: type] (x: t) returns (int) where t has get: proctype (t) returns (int)
            return (t$get(x))
        end unwrap
        start_up = proc () returns (int)
            f: proctype (bool) returns (int) signals (empty, found(int)) := read
            for i: int in items() do
                return (f(true))
                    except when found (n: int): return (unwrap[box](box$make(n))) end
            end
            return (0)
        end start_up";
    let (built, exe) = build(dir, spec, caller);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    assert_eq!(
        stdout_and_exit_code(Command::new(exe).output().unwrap()).1,
        Some(42)
    );

    for (change, replacement, call, symbol) in [
        ("b: bool", "b: char", "read('x')", "proc_read"),
        ("b: bool", "b, c: bool", "read(true, false)", "proc_read"),
        (
            "returns (int) signals",
            "returns (int, int) signals",
            "read(true)",
            "proc_read",
        ),
        ("found(int)", "found(real)", "read(true)", "proc_read"),
        ("found(int)", "other(int)", "read(true)", "proc_read"),
        ("found(int)", "found(int, int)", "read(true)", "proc_read"),
        (
            "yields (int)",
            "yields (char)",
            "it: itertype () yields (char) := items",
            "iter_items",
        ),
        (
            "yields (int)",
            "yields (real)",
            "for i: real in items() do end",
            "iter_items",
        ),
        (
            "returns (box)",
            "returns (int)",
            "box$make(1)",
            "proc_box$make",
        ),
        (
            "get = proc (x: box)",
            "get = proc (x: int)",
            "box$get(1)",
            "proc_box$get",
        ),
    ] {
        let main = format!("start_up = proc () {call} end start_up");
        let (output, _) = build(dir, &spec.replace(change, replacement), &main);
        rejected(output, &format!("CLU_v1_{symbol}"));
    }
    let (output, _) = build(
        dir,
        &spec.replace("found(int)", "found(real)"),
        "start_up = proc ()
            f: proctype (bool) returns (int) signals (empty, found(real)) := read
            f(true)
        end start_up",
    );
    rejected(output, "proc_read");
    for call in [
        "box$hidden(1)",
        "f: proctype (int) returns (int) := box$hidden",
    ] {
        let (output, _) = build(
            dir,
            "box = cluster is hidden rep = int
                hidden = proc (x: int) returns (int) end hidden
            end box",
            &format!("start_up = proc () {call} end start_up"),
        );
        rejected(output, "proc_box$hidden");
    }
    let (output, _) = build(
        dir,
        &spec.replace("(x: box) returns (int)", "(x: box) returns (real)"),
        "
        check = proc [t: type] () where t has get: proctype (t) returns (real) end check
        start_up = proc () check[box]() end start_up",
    );
    rejected(output, "proc_box$get");
}

#[test]
fn build_enforces_visibility_for_parameterized_cluster_routines() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("lib.clu"),
        "
        box = cluster [t: type] is make, get, each
            rep = t
            make = proc (v: t) returns (cvt) return (v) end make
            get = proc (b: cvt) returns (t) return (unwrap(b)) end get
            each = iter (b: cvt) yields (t)
                for x: t in yield_one(b) do yield (x) end
            end each
            unwrap = proc (x: t) returns (t) return (x) end unwrap
            yield_one = iter (x: t) yields (t) yield (x) end yield_one
        end box
        wrap = cluster is id
            rep = int
            id = proc [t: type] (x: t) returns (t) return (secret[t](x)) end id
            secret = proc [t: type] (x: t) returns (t) return (x) end secret
        end wrap
    ",
    )
    .unwrap();
    compile(dir, &["lib.clu"]);

    let valid_spec = "
        box = cluster [u: type] is make, get, each
            rep = int
            make = proc (v: u) returns (box[u]) end make
            get = proc (b: box[u]) returns (u) end get
            each = iter (b: box[u]) yields (u) end each
        end box
        wrap = cluster is id
            rep = string
            id = proc [u: type] (x: u) returns (u) end id
        end wrap";
    let caller = "
        start_up = proc () returns (int)
            b: box[int] := box[int]$make(20)
            total: int := box[int]$get(b)
            for v: int in box[int]$each(b) do
                total := total + v
            end
            return (total + wrap$id[int](2))
        end start_up";
    let (built, exe) = build(dir, valid_spec, caller);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    assert_eq!(
        stdout_and_exit_code(Command::new(exe).output().unwrap()).1,
        Some(42)
    );

    for (stale_spec, call, symbol) in [
        (
            "box = cluster [t: type] is unwrap
                rep = t
                unwrap = proc (x: t) returns (t) end unwrap
            end box",
            "box[int]$unwrap(1)",
            "CLU_v1_generic_box$unwrap",
        ),
        (
            "box = cluster [t: type] is unwrap
                rep = t
                unwrap = proc (x: t) returns (t) end unwrap
            end box",
            "f: proctype (int) returns (int) := box[int]$unwrap",
            "CLU_v1_generic_box$unwrap",
        ),
        (
            "box = cluster [t: type] is yield_one
                rep = t
                yield_one = iter (x: t) yields (t) end yield_one
            end box",
            "for x: int in box[int]$yield_one(1) do end",
            "CLU_v1_generic_box$yield_one",
        ),
        (
            "wrap = cluster is secret
                rep = int
                secret = proc [t: type] (x: t) returns (t) end secret
            end wrap",
            "wrap$secret[int](1)",
            "CLU_v1_generic_wrap$secret",
        ),
    ] {
        let (output, _) = build(
            dir,
            stale_spec,
            &format!("start_up = proc () {call} end start_up"),
        );
        rejected(output, symbol);
    }
}

#[test]
fn link_checks_references_that_constant_folding_removes() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let spec = "
        answer = proc () returns (int) end answer
        items = iter () yields (int) end items
        box = cluster is get, unused
            rep = int
            get = proc () returns (int) end get
            unused = proc () returns (real) end unused
        end box
        missing = proc () end missing";
    let implementation = "
        answer = proc () returns (int) return (42) end answer
        items = iter () yields (int) yield (42) end items
        box = cluster is get, unused
            rep = int
            get = proc () returns (int) return (42) end get
            unused = proc () returns (string) return (\"\") end unused
        end box";
    fs::write(dir.join("lib.spc"), spec).unwrap();
    fs::write(dir.join("current.clu"), implementation).unwrap();
    fs::write(
        dir.join("stale.clu"),
        "
        answer = proc () returns (bool) return (true) end answer
        items = iter () yields (bool) yield (true) end items
        box = cluster is get
            rep = int
            get = proc () returns (bool) return (true) end get
        end box",
    )
    .unwrap();
    compile(dir, &["current.clu"]);
    compile(dir, &["stale.clu"]);

    let locals = "
        other = proc () returns (int) return (1) end other
        more = iter () yields (int) yield (1) end more
        call = proc [t: type] () returns (int) where t has get: proctype () returns (int)
            return (t$get())
        end call";
    for (equates, body, symbol) in [
        ("", "if answer = other then return (1) end", "proc_answer"),
        ("", "if items = more then return (1) end", "iter_items"),
        ("", "if box$get = other then return (1) end", "proc_box$get"),
        (
            "",
            "same = answer = other if same then return (1) end",
            "proc_answer",
        ),
        (
            "",
            "same = items = more if same then return (1) end",
            "iter_items",
        ),
        (
            "alias = box$get same = alias = other",
            "if same then return (1) end",
            "proc_box$get",
        ),
        (
            "routine = proctype () returns (int)
             count = sequence[routine]$size(sequence[routine]$[answer, other])",
            "if count ~= 2 then return (1) end",
            "proc_answer",
        ),
        (
            "skip = true cor answer = other",
            "if ~skip then return (1) end",
            "proc_answer",
        ),
        ("", "return (42) return (answer())", "proc_answer"),
        ("", "return (42) return (call[box]())", "proc_box$get"),
    ] {
        let caller = format!(
            "{equates} {locals}
             start_up = proc () returns (int) {body} return (42) end start_up"
        );
        fs::write(dir.join("main.clu"), caller).unwrap();
        compile(dir, &["main.clu", "lib.spc"]);
        let build = |library: &str| {
            common::try_build_in(
                dir,
                &["main.clu", "lib.spc"],
                &["--library".as_ref(), library.as_ref()],
            )
        };
        let symbol = format!("CLU_v1_{symbol}$");
        rejected(link(dir, &["main.clu.o", "stale.clu.o"]), &symbol);
        rejected(build("stale.clu.o").0, &symbol);
        #[cfg(target_os = "linux")]
        rejected(
            link(
                dir,
                &[
                    "main.clu.o",
                    "stale.clu.o",
                    "--driver-arg=-Wl,--gc-sections",
                ],
            ),
            &symbol,
        );

        // The specification's stale `box$unused` and unimplemented `missing` are never named.
        let linked = link(dir, &["main.clu.o", "current.clu.o"]);
        let (built, exe) = build("current.clu.o");
        for (output, exe) in [(linked, dir.join("a.out")), (built, exe)] {
            assert!(
                output.status.success(),
                "{body}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                stdout_and_exit_code(Command::new(exe).output().unwrap()).1,
                Some(42),
                "{body}"
            );
        }
    }
}
