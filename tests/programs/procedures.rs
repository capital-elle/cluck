use std::fs;
use std::process::Command;

use super::{build_and_run, common, stdout_and_exit_code};

#[test]
fn procedures_keep_their_identity_in_containers_and_across_files() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "callback = proctype (int) returns (int)
        holder = record[f: callback]

        start_up = proc () returns (int)
            r: holder := holder${f: twice}
            a: array[callback] := array[callback]$[callback$copy(r.f), other]
            if a[1] ~= get_twice() cor callback$similar(a[1], a[2]) then return (1) end
            if ~callback$similar(a[1], twice) cor twice = other then return (2) end
            make: proctype (int) returns (number) := number$make
            read: proctype (number) returns (int) := number$read
            return (read(make(a[1](r.f(10)) + 2)))
        end start_up\n",
    )
    .unwrap();
    fs::write(
        dir.join("ops.clu"),
        "twice = proc (n: int) returns (int)
            return (n + n)
        end twice
        other = proc (n: int) returns (int)
            return (n + n)
        end other
        get_twice = proc () returns (proctype (int) returns (int))
            return (twice)
        end get_twice
        number = cluster is make, read
            rep = int
            make = proc (n: int) returns (cvt)
                return (n)
            end make
            read = proc (n: cvt) returns (int)
                f: proctype (int) returns (int) := local
                return (f(n))
            end read
            local = proc (n: int) returns (int)
                return (n)
            end local
        end number\n",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "ops.clu"], &[]))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(output), (String::new(), Some(42)));
}

#[test]
fn target_runs_once_before_arguments_and_can_skip_them() {
    let result = build_and_run(
        r#"callback = proctype (int, int) returns (int, bool)
        pair = proc (x, y: int) returns (int, bool)
            return (x * 10 + y, true)
        end pair
        mark = proc (i: int) returns (int)
            stream$puts(stream$primary_output(), int$unparse(i))
            return (i)
        end mark
        pick = proc (stop: bool) returns (callback) signals (stopped(int, int, int))
            mark(1)
            if stop then signal stopped(2, 3, 4) end
            return (pair)
        end pick
        start_up = proc () returns (int)
            x: int, ok: bool := pick(false)(mark(2), mark(3))
            if ~ok cor x ~= 23 then return (1) end
            pick(true)(mark(4), mark(5))
                except when stopped (a, b, c: int): return (a + b + c)
                end
            return (2)
        end start_up"#,
    );
    assert_eq!(result, ("1231".into(), Some(9)));
}

#[test]
fn indirect_calls_dispatch_sorted_signals_and_implicit_failure() {
    let result = build_and_run(
        r#"raise_it = proc (i: int) signals (alpha, zebra(int, string))
            if i = 1 then signal zebra(42, "z") end
            signal failure("oops")
        end raise_it
        start_up = proc () returns (int)
            f: proctype (int) signals (zebra(int, string), alpha) := raise_it
            out: stream := stream$primary_output()
            n: int := 0
            f(1)
                except when zebra (value: int, s: string):
                    n := value
                    stream$puts(out, s)
                end
            f(2)
                except when failure (message: string): stream$puts(out, message)
                end
            return (n)
        end start_up"#,
    );
    assert_eq!(result, ("zoops".into(), Some(42)));
}

#[test]
fn an_uninitialized_procedure_fails_on_read_before_arguments_run() {
    let result = build_and_run(
        r#"mark = proc () returns (int)
            stream$puts(stream$primary_output(), "unexpected")
            return (0)
        end mark
        ignore = proc (n: int)
        end ignore
        start_up = proc () returns (int)
            own saved: proctype (int)
            i: int := 0
            while i < 2 do
                f: proctype (int)
                if i = 0 then
                    f := ignore
                else
                    f(mark())
                        except when failure (s: string): stream$putl(stream$primary_output(), s)
                        end
                end
                i := i + 1
            end
            g: proctype (int) := saved
                except when failure (s: string): stream$putl(stream$primary_output(), s)
                end
            return (0)
        end start_up"#,
    );
    assert_eq!(
        result,
        (
            "uninitialized variable\nuninitialized variable\n".into(),
            Some(0)
        )
    );
}

#[test]
fn a_cluster_with_a_procedure_rep_cannot_call_an_uninitialized_address() {
    let result = build_and_run(
        r#"box = cluster is apply, invoke
            rep = proctype (int) returns (int)
            apply = proc (b: cvt, n: int) returns (int)
                return (b(n))
            end apply
            invoke = proc (b: box) returns (int)
                return (down(b)(1))
            end invoke
        end box
        start_up = proc () returns (int)
            b: box
            box$invoke(b)
                except when failure (s: string): stream$putl(stream$primary_output(), s)
                end
            return (box$apply(b, 1))
                except when failure (s: string):
                    stream$puts(stream$primary_output(), s)
                    return (0)
                end
        end start_up"#,
    );
    assert_eq!(
        result,
        (
            "uninitialized variable\nuninitialized variable".into(),
            Some(0)
        )
    );
}
