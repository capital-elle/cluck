use cluck::{Cli, driver};
use std::fs;

#[test]
fn compilation_reports_only_files_it_emitted() {
    let dir = tempfile::tempdir().unwrap();
    let implementation = dir.path().join("main.clu");
    let spec = dir.path().join("interface.spc");
    fs::write(
        &implementation,
        "answer = proc() returns (int)\nreturn (42)\nend answer\n",
    )
    .unwrap();
    fs::write(
        &spec,
        "external = proc [t: type, n: size] (x: t) size = int limit = n end external",
    )
    .unwrap();
    let cli = Cli {
        files: vec![implementation, spec],
        emit_assembly: true,
        ..Cli::default()
    };
    let report = driver::compile(&cli).unwrap();
    assert_eq!(report.len(), 1);
    assert_eq!(report[0].object, dir.path().join("main.clu.o"));
    assert_eq!(
        report[0].assembly.as_ref().unwrap(),
        &dir.path().join("main.clu.s")
    );
    assert!(report[0].object.is_file());
    assert!(report[0].assembly.as_ref().unwrap().is_file());
}

#[test]
fn compilation_does_not_report_stale_objects_when_emission_is_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.clu");
    let object = dir.path().join("main.clu.o");
    fs::write(
        &source,
        "answer = proc() returns (int)\nreturn (42)\nend answer\n",
    )
    .unwrap();
    fs::write(&object, "stale").unwrap();
    for phase in ["lex", "parse", "semantic", "codegen", "no-write"] {
        let cli = Cli {
            files: vec![source.clone()],
            lex: phase == "lex",
            parse: phase == "parse",
            semantic: phase == "semantic",
            codegen: phase == "codegen",
            no_write: phase == "no-write",
            ..Cli::default()
        };
        assert!(driver::compile(&cli).unwrap().is_empty(), "{phase}");
        assert_eq!(fs::read_to_string(&object).unwrap(), "stale");
    }
}

#[test]
fn compilation_errors_do_not_return_a_partial_report() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good.clu");
    let bad = dir.path().join("bad.clu");
    fs::write(
        &good,
        "answer = proc() returns (int)\nreturn (42)\nend answer\n",
    )
    .unwrap();
    fs::write(
        &bad,
        "broken = proc() returns (int)\nreturn (missing)\nend broken\n",
    )
    .unwrap();
    assert!(
        driver::compile(&Cli {
            files: vec![good, bad],
            ..Cli::default()
        })
        .is_err()
    );
}

#[test]
fn specification_constant_equates_are_checked() {
    for src in [
        "limit = 1 / 0\nexternal = proc()\nend external\n",
        "external = proc()\nlimit = 1 / 0\nend external\n",
        "external = proc [n: int] () alias = n limit = alias + 1 end external",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let spec = dir.path().join("interface.spc");
        fs::write(&spec, src).unwrap();
        assert!(
            driver::compile(&Cli {
                files: vec![spec],
                ..Cli::default()
            })
            .is_err(),
            "{src}"
        );
    }
}

#[test]
fn specification_constants_can_name_routines_from_later_files() {
    let dir = tempfile::tempdir().unwrap();
    let spec = dir.path().join("interface.spc");
    let helper = dir.path().join("helper.clu");
    fs::write(&spec, "f = helper\nexternal = proc()\nend external\n").unwrap();
    fs::write(&helper, "helper = proc()\nend helper\n").unwrap();
    assert!(
        driver::compile(&Cli {
            files: vec![spec, helper],
            no_write: true,
            ..Cli::default()
        })
        .is_ok()
    );
}
