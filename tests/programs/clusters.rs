//! Clusters and calls to their operations.

use std::fs;
use std::process::Command;

use super::stdout_and_exit_code;
use crate::common;

#[test]
fn a_program_calls_the_operations_of_a_cluster_in_another_file() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()
             stream$putl(out, int$unparse(counter$double(21)))
             n: int := 0
             n := counter$double(-1)
                 except when negative: n := 7
                 end
             stream$putl(out, int$unparse(n))
             return (0)
         end start_up\n",
    )
    .unwrap();
    fs::write(
        dir.join("counter.clu"),
        "counter = cluster is double
             rep = int
             double = proc (n: int) returns (int) signals (negative)
                 if n < 0 then
                     signal negative
                 end
                 return (add(n, n))
             end double
             add = proc (a, b: int) returns (int)
                 return (a + b)
             end add
         end counter\n",
    )
    .unwrap();
    // main.clu comes first, so its call names a cluster from a file that is added later.
    let output = Command::new(common::build_in(dir, &["main.clu", "counter.clu"], &[]))
        .output()
        .expect("compiled program should execute");
    let (stdout, code) = stdout_and_exit_code(output);
    assert_eq!(stdout, "42\n7\n");
    assert_eq!(code, Some(0));
}
