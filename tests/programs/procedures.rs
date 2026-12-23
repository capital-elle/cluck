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
            if ~callback$similar(twice, get_twice()) then return (3) end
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
fn real_and_byte_arguments_keep_their_bits_through_values_in_a_collection() {
    let result = build_and_run(
        r#"scale = proctype (real, char, bool) returns (real)
        double = proc (r: real, c: char, b: bool) returns (real)
            if c ~= '\377' cor ~b then return (0.0) end
            return (r * 2.0)
        end double
        halve = proc (r: real, c: char, b: bool) returns (real)
            if c ~= '\377' cor b then return (0.0) end
            return (r / 2.0)
        end halve
        start_up = proc () returns (int)
            scales: array[scale] := array[scale]$[double, halve]
            if scales[1](-1.25, '\377', true) ~= -2.5 then return (1) end
            if scales[2](-1.25, '\377', false) ~= -0.625 then return (2) end
            return (0)
        end start_up"#,
    );
    assert_eq!(result, (String::new(), Some(0)));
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

#[test]
fn viewing_an_assigned_cluster_as_a_procedure_cannot_raise_failure() {
    let result = build_and_run(
        "box = cluster is wrap, unwrap
            rep = proctype () returns (int)
            wrap = proc (f: rep) returns (cvt)
                return (f)
            end wrap
            unwrap = proc (b: box) returns (rep)
                return (down(b))
                    except when failure (wrong: int): signal failure(\"unexpected handler\") end
            end unwrap
        end box

        answer = proc () returns (int)
            return (42)
        end answer

        start_up = proc () returns (int)
            return (box$unwrap(box$wrap(answer))())
        end start_up",
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn builtin_int_div_and_minus_work_through_procedure_values() {
    let div_result = build_and_run(
        r#"div_fn = proctype (int, int) returns (int) signals (overflow, zero_divide)
        int_min = (-2) ** 63

        exercise = proc (div: div_fn) returns (string)
            out: string := int$unparse(div(-7, 2))
            begin
                n: int := div(10, 0)
                out := out || ",unexpected"
            end
                except when zero_divide: out := out || ",zero"
                end
            begin
                n: int := div(int_min, -1)
                out := out || ",unexpected"
            end
                except when overflow: out := out || ",overflow"
                end
            return (out)
        end exercise

        get_minus = proc () returns (proctype (int) returns (int) signals (overflow))
            neg: proctype (int) returns (int) signals (overflow) := int$minus
            return (neg)
        end get_minus

        start_up = proc () returns (int)
            out: stream := stream$primary_output()
            stream$puts(out, exercise(int$div))
            neg: proctype (int) returns (int) signals (overflow) := get_minus()
            stream$puts(out, "," || int$unparse(neg(42)))
            begin
                n: int := neg(int_min)
                stream$puts(out, ",unexpected")
            end
                except when overflow: stream$puts(out, ",neg_overflow")
                end
            return (0)
        end start_up"#,
    );
    assert_eq!(
        div_result,
        ("-4,zero,overflow,-42,neg_overflow".into(), Some(0))
    );

    let indirect_unhandled = common::build_and_run(
        r#"div_fn = proctype (int, int) returns (int) signals (overflow, zero_divide)
        run = proc (div: div_fn) returns (int)
            return (div(10, 0))
        end run
        start_up = proc () returns (int)
            return (run(int$div))
        end start_up"#,
    );
    let direct_unhandled = common::build_and_run(
        r#"run = proc () returns (int)
            return (10 / 0)
        end run
        start_up = proc () returns (int)
            return (run())
        end start_up"#,
    );
    assert_eq!(indirect_unhandled.stdout, b"");
    assert_eq!(
        String::from_utf8_lossy(&indirect_unhandled.stderr),
        "failure: unhandled exception: zero_divide\n"
    );
    assert_eq!(indirect_unhandled.status.code(), Some(1));
    assert_eq!(indirect_unhandled.stderr, direct_unhandled.stderr);
    assert_eq!(
        indirect_unhandled.status.code(),
        direct_unhandled.status.code()
    );
}

#[test]
fn builtin_array_operations_and_failures_work_through_procedure_values() {
    let result = build_and_run(
        r#"start_up = proc () returns (int)
            fill: proctype (int, int, char) returns (array[char]) signals (negative_size) :=
                array[char]$fill
            chars: array[char] := fill(3, 4, 'k')
            if chars[3] ~= 'k' cor chars[6] ~= 'k' cor string$ac2s(chars) ~= "kkkk" then return (2) end
            begin
                bad: array[char] := fill(1, -1, 'x')
                return (5)
            end
                except when negative_size:
                end

            fetch: proctype (array[int], int) returns (int) signals (bounds) := array[int]$fetch
            nums: array[int] := array[int]$[10, 20, 30]
            if fetch(nums, 2) ~= 20 then return (6) end
            begin
                v: int := fetch(nums, 4)
                return (7)
            end
                except when bounds:
                end

            a: array[int] := array[int]$create(9223372036854775807)
            addh: proctype (array[int], int) := array[int]$addh
            addh(a, 10)
            if a[9223372036854775807] ~= 10 then return (8) end
            addh(a, 20)
                except when failure (msg: string):
                    stream$puts(stream$primary_output(), msg)
                    return (0)
                end
            return (9)
        end start_up"#,
    );
    assert_eq!(result, ("high bound overflow".into(), Some(0)));
}

#[test]
fn builtin_struct_and_oneof_operations_work_through_procedure_values() {
    let result = build_and_run(
        r#"pair = struct[a: int, b: string]
        opt = oneof[none: null, some: int]

        start_up = proc () returns (int)
            eq: proctype (pair, pair) returns (bool) := pair$equal
            p1: pair := pair${a: 7, b: "ab" || "c"}
            p2: pair := pair${a: 7, b: "abc"}
            p3: pair := pair${a: 7, b: "abd"}
            p4: pair := pair${a: 8, b: "abc"}
            if ~eq(p1, p2) cor eq(p1, p3) cor eq(p1, p4) then return (1) end

            make_some: proctype (int) returns (opt) := opt$make_some
            value_none: proctype (opt) returns (null) signals (wrong_tag) := opt$value_none
            v: opt := make_some(42)
            if opt$value_some(v) ~= 42 then return (2) end
            n: null := value_none(opt$make_none(nil))
            begin
                n := value_none(v)
                return (3)
            end
                except when wrong_tag:
                end
            return (0)
        end start_up"#,
    );
    assert_eq!(result, (String::new(), Some(0)));
}

#[test]
fn builtin_procedure_values_keep_identity_across_files_and_distinguish_operations() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        r#"cb = proctype (int) returns (int)
        minus = proctype (int) returns (int) signals (overflow)

        start_up = proc () returns (int)
            m: proctype (int) returns (int) signals (overflow) := int$minus
            f: proctype (array[int], int) returns (int) signals (bounds) := array[int]$fetch
            g: proctype (record[a: int, b: string]) returns (int) :=
                record[a: int, b: string]$get_a
            if m ~= get_minus() cor ~minus$similar(m, get_minus()) then return (1) end
            if f ~= get_fetch() then return (2) end
            if g ~= get_a() then return (3) end
            if int$lt = int$le then return (4) end
            if cb$equal = cb$similar then return (5) end
            eq: proctype (cb, cb) returns (bool) := cb$equal
            if ~eq(int$copy, int$copy) then return (6) end
            return (0)
        end start_up"#,
    )
    .unwrap();
    fs::write(
        dir.join("ops.clu"),
        r#"get_minus = proc () returns (proctype (int) returns (int) signals (overflow))
            return (int$minus)
        end get_minus

        get_fetch = proc () returns (proctype (array[int], int) returns (int) signals (bounds))
            return (array[int]$fetch)
        end get_fetch

        get_a = proc () returns (proctype (record[b: string, a: int]) returns (int))
            return (record[b: string, a: int]$get_a)
        end get_a"#,
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "ops.clu"], &[]))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(output), (String::new(), Some(0)));
}

#[test]
fn user_cluster_and_equated_library_stream_procedure_values_coexist() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(dir.join("sys.equ"), "sys_stream = stream\n").unwrap();
    fs::write(
        dir.join("buffer.clu"),
        r#"buffer = cluster is create, puts, read
            rep = array[string]
            create = proc () returns (cvt)
                return (rep$new())
            end create
            puts = proc (s: cvt, text: string)
                rep$addh(s, text)
            end puts
            read = proc (s: cvt) returns (string)
                return (rep$reml(s))
            end read
        end buffer"#,
    )
    .unwrap();
    fs::write(
        dir.join("main.clu"),
        r#"start_up = proc () returns (int)
            lib_puts: proctype (sys_stream, string) signals (not_possible(string)) :=
                sys_stream$puts
            user_puts: proctype (buffer, string) := buffer$puts
            out: sys_stream := sys_stream$primary_output()
            buf: buffer := buffer$create()
            user_puts(buf, "cluster:")
            lib_puts(out, buffer$read(buf))
            lib_puts(out, "library")
            return (0)
        end start_up"#,
    )
    .unwrap();
    let output = Command::new(common::build_in(
        dir,
        &["sys.equ", "buffer.clu", "main.clu"],
        &[],
    ))
    .output()
    .unwrap();
    assert_eq!(
        stdout_and_exit_code(output),
        ("cluster:library".into(), Some(0))
    );
}

#[cfg(target_os = "linux")]
#[test]
fn stream_puts_passes_not_possible_payload_through_procedure_value() {
    let payload = "a".repeat(65536);
    let indirect = {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        fs::write(
            dir.join("main.clu"),
            format!(
                r#"start_up = proc () returns (int)
                    puts: proctype (stream, string) signals (not_possible(string)) := stream$puts
                    puts(stream$primary_output(), "{payload}")
                        except when not_possible (s: string):
                            signal failure(s)
                        end
                    return (0)
                end start_up"#
            ),
        )
        .unwrap();
        Command::new(common::build_in(dir, &["main.clu"], &[]))
            .stdout(fs::File::create("/dev/full").unwrap())
            .output()
            .unwrap()
    };
    let direct = {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        fs::write(
            dir.join("main.clu"),
            format!(
                r#"start_up = proc () returns (int)
                    stream$puts(stream$primary_output(), "{payload}")
                        except when not_possible (s: string):
                            signal failure(s)
                        end
                    return (0)
                end start_up"#
            ),
        )
        .unwrap();
        Command::new(common::build_in(dir, &["main.clu"], &[]))
            .stdout(fs::File::create("/dev/full").unwrap())
            .output()
            .unwrap()
    };

    let indirect_stderr = String::from_utf8(indirect.stderr).unwrap();
    let direct_stderr = String::from_utf8(direct.stderr).unwrap();
    assert!(!indirect_stderr.is_empty());
    assert_eq!(indirect_stderr, direct_stderr);
    assert_eq!(indirect.status.code(), Some(1));
    assert_eq!(indirect.status.code(), direct.status.code());
    assert_eq!(indirect_stderr, "failure: No space left on device\n");
}

#[test]
fn separate_files_share_routine_instances_and_their_own_variables() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        r#"
        start_up = proc () returns (int)
            a: proctype () returns (int) := next[1]
            if a ~= from_other() cor a = next[2] then return (1) end
            if a() ~= 11 cor next[2]() ~= 21 then return (2) end
            return (from_other()())
        end start_up
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("other.clu"),
        r#"
        from_other = proc () returns (proctype () returns (int))
            return (next[1])
        end from_other
        next = proc [n: int] () returns (int)
            own count: int := 0
            count := count + 1
            return (n * 10 + count)
        end next
    "#,
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "other.clu"], &[]))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(output), (String::new(), Some(12)));
}

#[test]
fn generic_cluster_shares_own_storage_and_converts_signal_payloads() {
    let result = build_and_run(
        r#"
        cell = cluster [t: type] is make, read, fail, step, again
            rep = t
            first = step[1]
            own calls: int := 0
            make = proc (x: t) returns (cvt) return (x) end make
            read = proc (c: cvt) returns (t) return (c) end read
            fail = proc (c: cvt) signals (bad(cvt)) signal bad(c) end fail
            step = proc [n: int] () returns (int)
                own local: int := n
                calls := calls + 1
                local := local + 1
                return (calls * 100 + local)
            end step
            again = proc () returns (int) return (first()) end again
        end cell
        start_up = proc () returns (int)
            c = cell[char]
            if c$step[1]() ~= 102 cor c$step[2]() ~= 203 then return (1) end
            if cell[int]$step[1]() ~= 102 cor c$again() ~= 303 then return (2) end
            c$fail(c$make('\377'))
                except when bad (v: c): if c$read(v) = '\377' then return (42) end end
            return (3)
        end start_up
    "#,
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn forwarded_parameters_survive_iterators_and_byte_and_word_storage() {
    let result = build_and_run(
        r#"
        pair = iter [t: type] (a,b:t) yields (t)
            yield (a)
            yield (b)
        end pair
        pick = proc [t: type, n: int] (a,b:t) returns (t)
            xs: array[t] := array[t]$[]
            for x:t in pair[t](a,b) do
                array[t]$addh(xs, echo[t](x))
            end
            return (xs[n])
        end pick
        echo = proc [t:type] (x:t) returns (t) return (x) end echo
        start_up = proc () returns (int)
            if pick[char, 2]('x', '\377') ~= '\377' then return (1) end
            if pick[real, 1](-1.25, 0.5) ~= -1.25 then return (2) end
            if pick[string, 2]("x","yes") ~= "yes" then return (3) end
            if pick[bool, 2](true,false) then return (4) end
            return (pick[int, 1](42, 99))
        end start_up
    "#,
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn generic_cluster_resignal_converts_a_byte_back_to_a_cluster_word() {
    let result = build_and_run(
        r#"
        cell = cluster [t: type] is fail, read
            rep = t
            fail = proc (f: proctype () signals (bad(t))) signals (bad(cvt))
                f() resignal bad
            end fail
            read = proc (v:cvt) returns (t) return (v) end read
        end cell
        send = proc () signals (bad(char)) signal bad('\377') end send
        start_up = proc () returns (int)
            cell[char]$fail(send)
                except when bad (v:cell[char]):
                    if cell[char]$read(v) = '\377' then return (42) end
                end
            return (1)
        end start_up
    "#,
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn recursion_can_change_the_type_and_forward_constant_parameters() {
    let result = build_and_run(
        r#"
        depth = proc [t:type, n:int] (remaining:int) returns (int)
            own calls: int := 0
            calls := calls + 1
            if remaining = 0 then return (calls + n) end
            return (depth[array[t], n](remaining - 1))
        end depth
        start_up = proc () returns (int)
            depth[int, 40](2)
            return (depth[array[array[int]], 40](0))
        end start_up
    "#,
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn free_library_procedures_keep_their_identity_across_modules() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("other.clu"),
        r#"who = proc () returns (proctype () returns (string))
            return (user_name)
        end who
        clock = proc () returns (proctype () returns (date))
            return (now_utc)
        end clock"#,
    )
    .unwrap();
    fs::write(
        dir.join("main.clu"),
        r#"start_up = proc () returns (int)
            identify = user_name
            if who() ~= identify cor who() = working_dir then return (1) end
            if clock() ~= now_utc cor clock() = now then return (2) end
            if who()() ~= user_name() then return (3) end
            if clock()().tz ~= "UTC" then return (4) end
            return (0)
        end start_up"#,
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "other.clu"], &[]))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(output), (String::new(), Some(0)));
}
