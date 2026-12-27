use super::files::run_with;
use crate::{build_and_run, common};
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
