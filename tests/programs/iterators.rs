use crate::{build_and_run, common, stdout_and_exit_code};
use std::{fs, process::Command};

#[test]
fn nested_for_loops_share_storage_and_stop_only_the_innermost_iterator() {
    let result = build_and_run(
        "start_up = proc () returns (int)
            total: int := 0
            for i: int, skip: bool in rows(1 + 1) do
                if skip then continue end
                for j: int in columns(i) do
                    total := total + j
                    break
                end
                total := total + i
            end
            return (total)
         end start_up

         rows = iter (n: int) yields (int, bool)
            yield (n, false)
            yield (100, true)
            yield (3, false)
         end rows

         columns = iter (i: int) yields (int)
            yield (i * 10)
            signal failure(\"continued after break\")
         end columns",
    );
    assert_eq!(result, (String::new(), Some(55)));
}

#[test]
fn empty_items_run_the_body_twice_even_when_it_handles_an_exception() {
    let result = build_and_run(
        "twice = iter ()
            yield
            yield
         end twice

         start_up = proc () returns (int)
            total: int := 0
            for in twice() do
                total := total / 0
                    except when zero_divide: total := total + 1 end
            end
            return (total)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(2)));
}

#[test]
fn a_failure_stops_both_iterators_and_reaches_the_caller() {
    let output = common::build_and_run(
        "once = iter ()
            yield
            signal failure(\"continued after overflow\")
         end once

         start_up = proc ()
            for in once() do
                for in once() do
                    n: int := 9223372036854775807 + 1
                end
            end
         end start_up",
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stderr, b"failure: unhandled exception: overflow\n");
}

#[test]
fn a_cluster_iterator_in_another_file_can_call_a_private_iterator() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc () returns (int)
            total: int := 0
            for i: int in counter$items() do total := total + i end
            return (total)
         end start_up",
    )
    .unwrap();
    fs::write(
        dir.join("counter.clu"),
        "counter = cluster is items
            rep = int
            items = iter () yields (int)
                n: int := 0
                for i: int in steps() do n := n + i end
                yield (n)
            end items
            steps = iter () yields (int)
                yield (20)
                yield (22)
            end steps
         end counter",
    )
    .unwrap();
    let program = common::build_in(dir, &["main.clu", "counter.clu"], &[]);
    let output = Command::new(program).output().unwrap();
    assert_eq!(stdout_and_exit_code(output), (String::new(), Some(42)));
}

#[test]
fn iterator_signals_go_to_the_loop_handler_with_their_full_payload() {
    let result = build_and_run(
        "items = iter () signals (done(int, int))
            yield
            signal done(20, 22)
         end items

         start_up = proc () returns (int)
            total: int := 0
            for in items() do total := total + 1 end
                except when done(a, b: int): total := total + a + b end
            return (total)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(43)));
}

#[test]
fn only_evaluated_reads_of_a_loop_variable_before_the_first_yield_fail() {
    let result = build_and_run(
        "flags = iter (flag: bool) yields (bool)
            yield (flag)
         end flags

         start_up = proc () returns (int)
            total: int := 0
            for x: bool in flags(false cand x) do
                if ~x then total := 1 end
            end
            for y: bool in flags(true cand y) do
                total := 100
            end except when failure(message: string):
                stream$putl(stream$primary_output(), message)
            end
            return (total)
         end start_up",
    );
    assert_eq!(result, ("uninitialized variable\n".to_owned(), Some(1)));
}
