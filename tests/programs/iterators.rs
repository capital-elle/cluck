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

#[test]
fn nested_stops_select_the_enclosing_routines_return_signal_or_handler() {
    let result = build_and_run(
        "once = iter ()
            yield except others: signal failure(\"caught stop\") end
            signal failure(\"resumed\")
         end once

         pick = proc (n: int) returns (int) signals (bad(int))
            for in once() do
                if n = 0 then exit done(1) end
                for in once() do
                    if n = 1 then return (10) end
                    if n = 2 then signal bad(20) end
                    exit done(11)
                end
            end except when done(x: int): return (x) end
            return (99)
         end pick

         start_up = proc () returns (int)
            total: int := pick(0) + pick(1) + pick(3)
            total := pick(2) except when bad(x: int): total := total + x end
            return (total)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn exception_and_exit_share_a_handler_and_the_next_pass_starts_fresh() {
    let result = build_and_run(
        "items = iter (n: int)
            yield
            if n ~= 1 then signal failure(\"resumed\") end
         end items

         fail = proc () signals (done(int))
            signal done(40)
         end fail

         start_up = proc () returns (int)
            total: int := 0
            n: int := 0
            while n < 3 do
                for in items(n) do
                    if n = 0 then exit done(2) end
                    if n = 2 then fail() end
                end except when done(x: int): total := total + x end
                n := n + 1
            end
            return (total)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn a_caught_return_expression_resumes_the_iterator_after_a_record_helper() {
    let result = build_and_run(
        "point = record[x: int]
         items = iter () yields (int)
            yield (0)
            yield (2)
         end items

         divide = proc (n: int) returns (int) signals (bad)
            if n = 0 then signal bad end
            return (84 / n)
         end divide

         start_up = proc () returns (int)
            for n: int in items() do
                p: point := point${x: n}
                if point$similar(p, p) then
                    return (divide(p.x)) except when bad: end
                end
            end
            return (99)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn returning_from_nested_loops_ends_the_iterator() {
    let result = build_and_run(
        "once = iter ()
            yield
            signal failure(\"resumed\")
         end once

         items = iter () yields (int)
            for in once() do
                for in once() do
                    yield (42)
                    return
                end
            end
            signal failure(\"fell through\")
         end items

         start_up = proc () returns (int)
            total: int := 0
            for n: int in items() do total := total + n end
            return (total)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn breaking_a_recursive_yield_stops_every_active_iterator() {
    let result = build_and_run(
        "descend = iter (n: int) yields (int)
            yield (n)
            if n > 0 then
                for i: int in descend(n - 1) do
                    yield (i)
                    if i = 1 then signal failure(\"resumed\") end
                end
                signal failure(\"fell through\")
            end
         end descend

         start_up = proc () returns (int)
            total: int := 0
            for i: int in descend(3) do
                total := total * 10 + i
                if i = 1 then break end
            end
            return (total - 300)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(21)));
}

#[test]
fn an_inner_exception_reaches_others_without_stopping_the_outer_iterator() {
    let result = build_and_run(
        "twice = iter ()
            yield
            yield
         end twice

         start_up = proc () returns (int)
            total: int := 0
            for in twice() do
                for in twice() do
                    total := total / 0
                end except others (name: string):
                    stream$putl(stream$primary_output(), name)
                    total := total + 1
                end
            end
            return (total)
         end start_up",
    );
    assert_eq!(result, ("zero_divide\nzero_divide\n".to_owned(), Some(2)));
}

#[test]
fn for_assigns_existing_variables_only_when_the_iterator_yields() {
    let result = build_and_run(
        "start_up = proc () returns (int)
            n: int := 3
            done: bool := false
            total: int := 0
            for n, done in rows(n) do
                total := total + n
            end
            for n in empty() do return (1) end
            if done then return (total + n) end
            return (2)
         end start_up

         rows = iter (start: int) yields (int, bool)
            yield (start, false)
            yield (start + 1, true)
         end rows

         empty = iter () yields (int) end empty",
    );
    assert_eq!(result, (String::new(), Some(11)));
}

#[test]
fn builtin_ranges_include_the_endpoint_and_stop_on_break() {
    let result = build_and_run(
        "start_up = proc () returns (int)
            total: int := 0
            for i: int in int$from_to(2, 1) do return (1) end
            for i: int in int$from_to_by(5, 1, -2) do
                total := total + i
            end
            for i: int in int$from_to(9223372036854775806, 9223372036854775807) do
                total := total + (i - 9223372036854775800)
            end
            if total ~= 22 then return (2) end
            for i: int in int$from_to_by(3, 1, 0) do
                total := total + i
                if total >= 28 then break end
            end
            return (total)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(28)));
}

#[test]
fn builtin_collection_iterators_share_the_loop_body_convention() {
    let result = build_and_run(
        r#"start_up = proc () returns (int)
            a: array[string] := array[string]$["a", "b"]
            array[string]$set_low(a, -1)
            total: int := 0
            for text: string in array[string]$elements(a) do
                for c: char in string$chars(text) do
                    total := total * 10 + (char$c2i(c) - 96)
                end
                a[0] := "c"
            end
            for i: int in array[string]$indexes(a) do total := total + i end
            s: sequence[bool] := sequence[bool]$[true, false]
            for flag: bool in sequence[bool]$elements(s) do
                if flag then total := total * 2 end
            end
            for i: int in sequence[bool]$indexes(s) do total := total + i end
            return (total)
         end start_up"#,
    );
    assert_eq!(result, (String::new(), Some(27)));
}

#[test]
fn elements_come_from_the_current_array_over_the_original_indexes() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        r#"start_up = proc ()
            po: stream := stream$primary_output()
            a: array[int] := array[int]$[1: 10, 20, 30]
            for i: int in array[int]$elements(a) do
                stream$puts(po, int$unparse(i) || " ")
                for j: int in int$from_to(1, 100) do array[int]$addh(a, j) end
                a[3] := i + 1
            end
            stream$putl(po, int$unparse(array[int]$size(a)))
            b: array[char] := array[char]$[1: 'a', 'b', 'c']
            for c: char in array[char]$elements(b) do
                stream$putc(po, c)
                array[char]$addl(b, 'z')
                array[char]$set_low(b, 1)
            end
            for i: int in array[char]$indexes(b) do
                stream$puts(po, " " || int$unparse(i))
                array[char]$trim(b, 1, 1)
            end
            stream$putl(po, "")
         end start_up"#,
    )
    .unwrap();
    for level in ["-O0", "-O1", "-O2", "-O3"] {
        let program = common::build_in(dir, &["main.clu"], &[level.as_ref()]);
        let output = Command::new(program).output().unwrap();
        assert_eq!(
            stdout_and_exit_code(output),
            ("10 20 21 303\naaa 1 2 3 4 5 6\n".to_owned(), Some(0)),
            "{level}"
        );
    }
}

#[test]
fn builtin_iterators_yield_every_kind_of_element() {
    let result = build_and_run(
        r#"start_up = proc ()
            po: stream := stream$primary_output()
            for r: real in array[real]$elements(array[real]$[0.5, 2.25]) do
                stream$puts(po, real$unparse(r) || " ")
            end
            for b: bool in array[bool]$elements(array[bool]$[true, false, true]) do
                if b then stream$puts(po, "t") else stream$puts(po, "f") end
            end
            for n: null in array[null]$elements(array[null]$[nil, nil]) do
                stream$puts(po, "n")
            end
            for c: char in sequence[char]$elements(sequence[char]$['x', 'y']) do
                stream$putc(po, c)
            end
            for x: any in array[int]$elements(array[int]$[7]) do
                stream$puts(po, int$unparse(force[int](x)))
            end
            for c: cell in array[cell]$elements(array[cell]$[cell$make(8), cell$make(9)]) do
                stream$puts(po, int$unparse(cell$get(c)))
            end
            show[bool](array[bool]$[true, false])
            show[string](array[string]$["p", "q"])
            stream$putl(po, "")
         end start_up

         show = proc [t: type] (a: array[t]) where t has equal: proctype (t, t) returns (bool)
            for x: t in array[t]$elements(a) do
                if x = array[t]$bottom(a)
                    then stream$puts(stream$primary_output(), "=")
                    else stream$puts(stream$primary_output(), "~")
                end
            end
         end show

         cell = cluster is make, get
            rep = int
            make = proc (i: int) returns (cvt) return (i) end make
            get = proc (c: cvt) returns (int) return (c) end get
         end cell"#,
    );
    assert_eq!(result, (".5 2.25 tftnnxy789=~=~\n".to_owned(), Some(0)));
}

#[test]
fn builtin_iterator_ranges_reach_the_int_limits_and_can_be_empty() {
    let result = build_and_run(
        r#"start_up = proc ()
            po: stream := stream$primary_output()
            max: int := 9223372036854775807
            for i: int in int$from_to(max - 1, max) do stream$putl(po, int$unparse(i)) end
            min: int := -max - 1
            for i: int in int$from_to(min, min + 1) do stream$putl(po, int$unparse(i)) end
            for i: int in int$from_to(1, 0) do stream$putl(po, "nonempty") end
            for i: int in int$from_to(max, min) do stream$putl(po, "nonempty") end
            a: array[string] := array[string]$create(max)
            for s: string in array[string]$elements(a) do stream$putl(po, "nonempty") end
            for i: int in array[string]$indexes(a) do stream$putl(po, "nonempty") end
            array[string]$addh(a, "last")
            for s: string in array[string]$elements(a) do stream$putl(po, s) end
            b: array[bool] := array[bool]$[min + 1: true]
            for i: int in array[bool]$indexes(b) do stream$putl(po, int$unparse(i)) end
            for s: string in sequence[string]$elements(sequence[string]$[]) do
                stream$putl(po, "nonempty")
            end
         end start_up"#,
    );
    assert_eq!(
        result,
        (
            "9223372036854775806\n9223372036854775807\n-9223372036854775808\n\
             -9223372036854775807\nlast\n-9223372036854775807\n"
                .to_owned(),
            Some(0)
        )
    );
}

#[test]
fn collecting_garbage_in_a_loop_body_keeps_the_array_alive() {
    let result = build_and_run(
        r#"start_up = proc ()
            total: int := 0
            for s: string in array[string]$elements(names(300)) do
                junk: array[int] := array[int]$fill(1, 50000, 7)
                total := total + string$size(s) + array[int]$size(junk)
            end
            stream$putl(stream$primary_output(), int$unparse(total))
         end start_up

         names = proc (n: int) returns (array[string])
            a: array[string] := array[string]$new()
            for i: int in int$from_to(1, n) do
                array[string]$addh(a, "name " || int$unparse(i))
            end
            return (a)
         end names"#,
    );
    assert_eq!(result, ("15002292\n".to_owned(), Some(0)));
}

#[test]
fn removing_the_next_element_raises_failure_at_the_for_statement() {
    let result = build_and_run(
        "start_up = proc ()
            a: array[int] := array[int]$[1, 2]
            for i: int in array[int]$elements(a) do
                removed: int := array[int]$remh(a)
            end except when failure(message: string):
                stream$putl(stream$primary_output(), message)
            end
         end start_up",
    );
    assert_eq!(
        result,
        ("unhandled exception: bounds\n".to_owned(), Some(0))
    );
}

#[test]
fn iterator_values_share_the_callback_and_signal_convention() {
    let result = build_and_run(
        "source = itertype (int) yields (int, bool) signals (z, done(int, int))
         rows = iter (n: int) yields (int, bool) signals (done(int, int), z)
            yield (n, true)
            signal done(20, 19)
         end rows

         sum = proc (it: source) returns (int)
            total: int := 0
            for i: int, take: bool in it(3) do
                if take then total := total + i end
            end except when done(a, b: int): total := total + a + b end
            return (total)
         end sum

         start_up = proc () returns (int)
            return (sum(rows))
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn iterator_target_is_evaluated_once_before_arguments() {
    let result = build_and_run(
        "source = itertype (int, int) yields (int)
         choose = proc (state: array[int]) returns (source)
            state[1] := state[1] + 1
            return (int$from_to)
         end choose

         start_up = proc () returns (int)
            state: array[int] := array[int]$[3]
            total: int := 0
            for i: int in choose(state)(state[1], 6) do
                total := total + i
            end
            return (total)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(15)));
}

#[test]
fn iterator_equates_keep_identity_and_work_through_sequences() {
    let result = build_and_run(
        "counter = cluster is items
            rep = int
            items = iter () yields (int)
                yield (42)
                signal failure(\"continued after return\")
            end items
         end counter

         start_up = proc () returns (int)
            source = itertype () yields (int)
            items = counter$items
            sources = sequence[source]$[items]
            same = source$equal(sources[1], items)
            i: int := 0
            if same cand source$similar(source$copy(items), counter$items) then
                for n: int in sources[i + 1]() do return (n) end
            end
            return (0)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(42)));
}

#[test]
fn iterator_values_keep_their_identity_across_files() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "walk = itertype (array[int]) yields (int)
         start_up = proc () returns (int)
            if each ~= get_each() cor ~walk$similar(each, get_each()) then return (1) end
            elements: walk := array[int]$elements
            if elements ~= get_elements() then return (2) end
            if ~walk$similar(elements, get_elements()) then return (3) end
            if elements = array[int]$indexes cor elements = each then return (4) end
            return (0)
         end start_up",
    )
    .unwrap();
    fs::write(
        dir.join("ops.clu"),
        "walk = itertype (array[int]) yields (int)
         each = iter (a: array[int]) yields (int)
            for i: int in array[int]$elements(a) do yield (i) end
         end each
         get_each = proc () returns (walk)
            return (each)
         end get_each
         get_elements = proc () returns (walk)
            return (array[int]$elements)
         end get_elements",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "ops.clu"], &[]))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(output), (String::new(), Some(0)));
}

#[test]
fn returning_from_nested_loops_stops_both_iterator_values() {
    let result = build_and_run(
        r#"source = itertype (real) yields (real)
         two = iter (r: real) yields (real)
            yield (r)
            yield (r + 1.0)
            stream$puts(stream$primary_output(), "finished ")
         end two
         find = proc (outer, inner: source) returns (real)
            for a: real in outer(0.5) do
                for b: real in inner(a) do
                    if a + b > 2.5 then return (a * 10.0 + b) end
                end
            end
            return (0.0)
         end find
         start_up = proc () returns (int)
            if find(two, two) ~= 16.5 then return (1) end
            return (0)
         end start_up"#,
    );
    // Only the first inner loop runs to the end of its iterator.
    assert_eq!(result, ("finished ".into(), Some(0)));
}

#[test]
fn an_uninitialized_iterator_fails_before_its_arguments_run() {
    let result = build_and_run(
        r#"mark = proc () returns (int)
            stream$puts(stream$primary_output(), "unexpected")
            return (0)
         end mark
         start_up = proc ()
            it: itertype (int)
            for in it(mark()) do end
                except when failure (s: string): stream$puts(stream$primary_output(), s) end
         end start_up"#,
    );
    assert_eq!(result, ("uninitialized variable".into(), Some(0)));
}

#[test]
fn indirect_builtin_iterator_preserves_character_bytes() {
    let result = build_and_run(
        r#"sum = proc (chars: itertype (string) yields (char)) returns (int)
            total: int := 0
            for c: char in chars("\200A") do
                total := total + char$c2i(c)
            end
            return (total)
         end sum

         start_up = proc () returns (int)
            return (sum(string$chars))
         end start_up"#,
    );
    assert_eq!(result, (String::new(), Some(193)));
}

#[test]
fn nested_loop_bodies_share_assignment_bits_with_the_caller() {
    let result = build_and_run(
        r#"once = iter() yields (int)
            yield (0)
        end once
        start_up = proc() returns (int)
            n, item, unset: int
            for item in once() do
                for i: int in once() do
                    n := unset
                        except when failure (*): n := 42 end
                    break
                end
                break
            end
            return (n + item)
        end start_up"#,
    );
    assert_eq!(result, (String::new(), Some(42)));
}
