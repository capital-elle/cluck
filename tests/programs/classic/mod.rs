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
