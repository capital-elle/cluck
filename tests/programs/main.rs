//! Compile CLU programs, link them against the real libcluck, and check what they do when run.

#[path = "../common/mod.rs"]
mod common;

mod any;
mod arrays;
mod classic;
mod clusters;
mod dates;
mod equates;
mod evaluation;
mod exceptions;
mod failures;
mod file_names;
mod files;
mod interfaces;
mod iterators;
mod operations;
mod output;
mod own_variables;
mod procedures;
mod reals;
mod records;
mod start_up;
mod strings;
mod tagged_unions;

use std::process::Output;

fn build_and_run(src: &str) -> (String, Option<i32>) {
    stdout_and_exit_code(common::build_and_run(src))
}

/// Check the program wrote nothing to stderr, and return its stdout and exit code.
fn stdout_and_exit_code(output: Output) -> (String, Option<i32>) {
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        String::from_utf8(output.stdout).unwrap(),
        output.status.code(),
    )
}

fn build_and_run_exit_code(src: &str) -> Option<i32> {
    common::build_and_run(src).status.code()
}
