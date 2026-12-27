use super::files::run_with;
use crate::{build_and_run, common, stdout_and_exit_code};
use std::fs;

#[test]
fn appendix_ii_and_iii_signatures() {
    let result = build_and_run(include_str!("signatures.clu"));
    assert_eq!(result, (String::new(), Some(0)));
}

fn reject(source: &str, diagnostic: &str) {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("main.clu"), source).unwrap();
    let (output, _) = common::try_build_in(dir, &["main.clu"], &[]);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "accepted {source}");
    assert!(error.contains(diagnostic), "{error}");
}

#[test]
fn routine_values_require_the_correct_component_operation() {
    reject(
        "start_up = proc ()
            copy: proctype (array[any]) returns (array[any]) := array[any]$copy
         end start_up",
        "element requires 'Any$copy'",
    );
    reject(
        "item = cluster is similar
            rep = int
            similar = proc (a, b: cvt) returns (bool) return (a = b) end similar
         end item
         start_up = proc ()
            list = array[item]
            compare: proctype (list, list) returns (bool) := list$similar1
         end start_up",
        "element requires 'item$equal'",
    );
}

#[test]
fn routine_values_require_matching_signal_payloads() {
    reject(
        "start_up = proc ()
            open: proctype (file_name, string) returns (stream) signals (not_possible(int))
                := stream$open
         end start_up",
        "got proctype(File_name, String) returns(Stream) signals(not_possible(String))",
    );
}

#[test]
fn priority_queue_obeys_its_comparator_and_signals_empty() {
    let result = build_and_run(include_str!("priority_queue.clu"));
    assert_eq!(result, ("1 2 2 4 empty\n4 2 2 1 empty\n".into(), Some(0)));
}

#[test]
fn formatter_wraps_and_recovers_from_bad_commands() {
    let input = "red\n.bad ignored\nblue jay\n.br\ncat\nowl\n.nf\nlong  line\n.fi\nfin\n.\nis\n";
    let (_dir, output) = run_with(include_str!("formatter.clu"), &[], input);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        output.stdout,
        b"red blue\njay\ncat owl\nlong  line\nfin is\n"
    );
    assert_eq!(
        output.stderr,
        b"2: bad is not a command\n11: missing command\n"
    );
}

#[test]
fn substitution_uses_the_longest_match_without_rescanning_output() {
    let result = build_and_run(include_str!("substitution.clu"));
    assert_eq!(result, ("Xb!ab\n".into(), Some(0)));
}

#[test]
fn separate_compilation_checks_signal_payloads_in_callback_types() {
    use super::interfaces::{compile, link, rejected};

    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let spec = "visit = proc (f: proctype () signals (found(int))) end visit";
    fs::write(dir.join("visit.spc"), spec).unwrap();
    fs::write(
        dir.join("caller.clu"),
        "pick = proc () signals (found(int)) signal found(7) end pick
         start_up = proc () visit(pick) end start_up",
    )
    .unwrap();
    compile(dir, &["caller.clu", "visit.spc"]);

    let implementation = r#"
        visit = proc (f: proctype () signals (found(int)))
            f() except when found (n: int):
                stream$putl(stream$primary_output(), int$unparse(n))
            end
        end visit"#;
    fs::write(dir.join("visit.clu"), implementation).unwrap();
    compile(dir, &["visit.clu"]);
    let objects = ["caller.clu.o", "visit.clu.o"];
    let linked = link(dir, &objects);
    assert!(linked.status.success(), "{linked:?}");
    let output = std::process::Command::new(dir.join("a.out"))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(output), ("7\n".into(), Some(0)));

    fs::write(
        dir.join("visit.clu"),
        "visit = proc (f: proctype () signals (found(bool))) end visit",
    )
    .unwrap();
    compile(dir, &["visit.clu"]);
    rejected(link(dir, &objects), "CLU_v1_proc_visit");
}

#[test]
fn skipped_operands_guard_indirect_calls_at_compile_time_and_runtime() {
    let result = build_and_run(include_str!("short_circuit.clu"));
    assert_eq!(result, ("called\nyes\n".into(), Some(0)));
}

#[test]
fn nested_iterator_exits_leave_the_file_at_the_next_line() {
    let input = "one  two # ignored\n\nthree\tfour! ignored\nnext line\n";
    let (_dir, output) = run_with(include_str!("word_count.clu"), &[("words.txt", input)], "");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"4\nnext line\n");
    assert_eq!(output.stderr, b"cannot open missing.txt\n");
}
