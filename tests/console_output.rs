mod common;

use std::fs;
use std::process::{Command, Output};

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

#[test]
fn prints_strings_and_numbers_to_standard_output() {
    let (stdout, code) = build_and_run(
        "start_up = proc() returns (int)
             out: stream := stream$primary_output()
             stream$puts(out, \"6 * 7 = \")
             stream$putl(out, int$unparse(6 * 7))
             stream$putl(out, \"\")
             stream$puts(out, \"no newline\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "6 * 7 = 42\n\nno newline");
    assert_eq!(code, Some(0));
}

#[test]
fn output_from_loops_and_procedures_appears_in_execution_order() {
    let (stdout, code) = build_and_run(
        "count = proc(out: stream, n: int)
             i: int := 1
             while i <= n do
                 stream$puts(out, int$unparse(i))
                 if i < n then
                     stream$puts(out, \",\")
                 end
                 i := i + 1
             end
             stream$putl(out, \"\")
         end count

         start_up = proc() returns (int)
             count(stream$primary_output(), 3)
             count(stream$primary_output(), 0)
             stream$putl(stream$primary_output(), int$unparse(-12))
             return (7)
         end start_up\n",
    );
    assert_eq!(stdout, "1,2,3\n\n-12\n");
    assert_eq!(code, Some(7));
}

#[test]
fn arguments_to_an_output_operation_are_evaluated_once_from_left_to_right() {
    let (stdout, code) = build_and_run(
        "first = proc() returns (stream)
             out: stream := stream$primary_output()
             stream$puts(out, \"<first>\")
             return (out)
         end first

         second = proc() returns (string)
             stream$puts(stream$primary_output(), \"<second>\")
             return (\"done\")
         end second

         start_up = proc() returns (int)
             stream$putl(first(), second())
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "<first><second>done\n");
    assert_eq!(code, Some(0));
}

#[test]
fn multiple_assignment_unpacks_call_results_and_swaps_values() {
    let (stdout, code) = build_and_run(
        "divmod = proc (a, b: int) returns (int, int)
             return (a / b, a // b)
         end divmod

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             q, r: int
             q, r := divmod(17, 5)
             q, r := r, q

             a, b, c: int
             a, b, c := q, r, q + r
             a, b, c := b, c, a

             stream$puts(out, int$unparse(a))
             stream$puts(out, \",\")
             stream$puts(out, int$unparse(b))
             stream$puts(out, \",\")
             stream$putl(out, int$unparse(c))
             return (a * 10 + c)
         end start_up\n",
    );
    assert_eq!(stdout, "3,5,2\n");
    assert_eq!(code, Some(32));
}

#[test]
fn declarations_initialized_from_a_call_receive_its_results_in_order() {
    let (stdout, code) = build_and_run(
        "divmod = proc (a, b: int) returns (int, int)
             return (a / b, a // b)
         end divmod

         describe = proc (n: int) returns (string, int, bool)
             return (int$unparse(n), n * n, n > 2)
         end describe

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             q, r: int := divmod(17, 5)
             i: int := 1
             while i <= 3 do
                 s: string, square: int, big: bool := describe(i)
                 stream$puts(out, s)
                 stream$puts(out, \"=\")
                 stream$puts(out, int$unparse(square))
                 if big then
                     stream$puts(out, \"!\")
                 end
                 stream$puts(out, \" \")
                 i := i + 1
             end
             stream$puts(out, int$unparse(q))
             stream$puts(out, \",\")
             stream$putl(out, int$unparse(r))
             return (q * 10 + r)
         end start_up\n",
    );
    assert_eq!(stdout, "1=1 2=4 3=9! 3,2\n");
    assert_eq!(code, Some(32));
}

#[test]
fn equated_real_constant_is_used_in_a_computation() {
    let (stdout, code) = build_and_run(
        "area = proc (r: real) returns (real)
             pi = 3.14159
             return (pi * r * r)
         end area

         start_up = proc () returns (int)
             stream$putl(stream$primary_output(), real$unparse(area(2.0)))
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "12.56636\n");
    assert_eq!(code, Some(0));
}

#[test]
fn equates_are_evaluated_at_compile_time_with_run_time_semantics() {
    let (stdout, code) = build_and_run(
        "show = proc (out: stream, label: string, b: bool)
             stream$puts(out, label)
             if b then
                 stream$putl(out, \"=true\")
             else
                 stream$putl(out, \"=false\")
             end
         end show

         start_up = proc () returns (int)
             total = first + second * 2
             first = second + 1
             second = 10
             quotient = -7 / 2
             remainder = -7 // 2
             int_min = (-2) ** 63
             power = 2 ** 3 ** 2
             parsed = int$parse(\"-42\")
             text = int$unparse(int_min)
             greeting = \"hello\"
             initial = 'h'
             nothing = nil
             skipped_and = false cand (1 / 0 = 0)
             skipped_or = true cor (1 / 0 = 0)
             high_char = '\\377' > 'a'
             high_string = \"\\377\" > \"a\"
             no_nils_differ = nil ~= nothing
             out: stream := stream$primary_output()
             stream$putl(out, int$unparse(total))
             stream$putl(out, int$unparse(quotient))
             stream$putl(out, int$unparse(remainder))
             stream$putl(out, text)
             stream$putl(out, int$unparse(int_min))
             stream$putl(out, int$unparse(power))
             stream$putl(out, int$unparse(parsed))
             stream$putl(out, greeting)
             stream$putl(out, string$ac2s(array[char]$[initial]))
             n: null := nothing
             show(out, \"and\", skipped_and)
             show(out, \"or\", skipped_or)
             show(out, \"char\", high_char)
             show(out, \"string\", high_string)
             show(out, \"nil\", no_nils_differ)
             return (total - parsed)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "31\n-4\n1\n-9223372036854775808\n-9223372036854775808\n512\n-42\nhello\nh\n\
         and=false\nor=true\nchar=true\nstring=true\nnil=false\n"
    );
    assert_eq!(code, Some(73));
}

#[test]
fn equates_are_scoped_to_the_block_that_binds_them() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             outer = 1
             out: stream := stream$primary_output()
             i: int := 0
             while i < 3 do
                 step = outer
                 if i = 0 then
                     label = 100
                     stream$putl(out, int$unparse(label + outer))
                 elseif i = 1 then
                     label = \"one\"
                     stream$putl(out, label)
                 else
                     label = -5
                     stream$putl(out, int$unparse(label))
                 end
                 i := i + step
             end
             begin
                 base = 40
                 begin
                     extra = base + outer + 1
                     i := i + extra
                 end
             end
             begin
                 c = 1
             end
             stream$putl(out, int$unparse(i))
             return (i)
         end start_up\n",
    );
    assert_eq!(stdout, "101\none\n-5\n45\n");
    assert_eq!(code, Some(45));
}

#[test]
fn module_equates_are_shared_by_routines_in_the_same_file() {
    let (stdout, code) = build_and_run(
        "limit = base + 1
         base = 40
         label = \"limit: \"

         show_limit = proc (out: stream)
             stream$puts(out, label)
             stream$putl(out, int$unparse(limit))
         end show_limit

         start_up = proc () returns (int)
             next_limit = limit + 1
             out: stream := stream$primary_output()
             show_limit(out)
             stream$putl(out, int$unparse(next_limit))
             return (limit)
         end start_up\n",
    );
    assert_eq!(stdout, "limit: 41\n42\n");
    assert_eq!(code, Some(41));
}

#[test]
fn module_equates_with_the_same_name_are_private_to_each_file() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "value = 42
         prefix = \"main: \"
         main_only = 1

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             stream$puts(out, prefix)
             stream$putl(out, int$unparse(value + main_only))
             stream$putl(out, describe())
             return (0)
         end start_up\n",
    )
    .unwrap();
    fs::write(
        dir.join("helper.clu"),
        "value = \"helper\"

         describe = proc () returns (string)
             main_only: int := 2
             if main_only = 2 then
                 return (value)
             end
             return (\"\")
         end describe\n",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "helper.clu"], &[]))
        .output()
        .expect("compiled program should execute");
    let (stdout, code) = stdout_and_exit_code(output);
    assert_eq!(stdout, "main: 43\nhelper\n");
    assert_eq!(code, Some(0));
}

#[test]
fn type_equates_name_their_types_at_every_scope() {
    let (stdout, code) = build_and_run(
        "out_type = stream
         count = int

         show = proc (out: out_type, n: count)
             text = string
             s: text := int$unparse(n)
             out_type$putl(out, s)
         end show

         start_up = proc () returns (count)
             total = count$parse(\"7\")
             out: out_type := out_type$primary_output()
             begin
                 ai = array[count]
                 xs: ai := ai$[total, 8]
                 show(out, total)
             end
             return (total)
         end start_up\n",
    );
    assert_eq!(stdout, "7\n");
    assert_eq!(code, Some(7));
}

#[test]
fn signature_types_resolve_in_the_file_that_defines_them() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "text = int

         start_up = proc () returns (text)
             n: text := 42
             stream$putl(stream$primary_output(), greet(\"hello\"))
             return (n)
         end start_up\n",
    )
    .unwrap();
    fs::write(
        dir.join("helper.clu"),
        "text = string

         greet = proc (name: text) returns (text)
             return (name)
         end greet\n",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "helper.clu"], &[]))
        .output()
        .expect("compiled program should execute");
    let (stdout, code) = stdout_and_exit_code(output);
    assert_eq!(stdout, "hello\n");
    assert_eq!(code, Some(42));
}

#[test]
fn own_variables_keep_their_values_between_calls() {
    let (stdout, code) = build_and_run(
        "divmod = proc (a, b: int) returns (int, int)
             return (a / b, a // b)
         end divmod

         next_id = proc (out: stream, prefix: string)
             own count: int := 0
             own label: string := prefix
             own q, r: int := divmod(17, 5)
             count := count + 1
             stream$puts(out, label)
             stream$puts(out, int$unparse(count * 100 + q * 10 + r))
             stream$puts(out, \" \")
         end next_id

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             next_id(out, \"a\")
             next_id(out, \"b\")
             next_id(out, \"c\")
             stream$putl(out, \"\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "a132 a232 a332 \n");
    assert_eq!(code, Some(0));
}

#[test]
fn the_collector_keeps_objects_that_only_own_variables_refer_to() {
    // The string is allocated at run time, so only the own variable refers to it once the first
    // call returns. If the collector didn't scan own variables, the loop's garbage would reuse
    // its memory. The junk strings have as many digits as the saved one, so they come from the
    // same size class.
    let (stdout, code) = build_and_run(
        "saved = proc () returns (string)
             own s: string := int$unparse(123456789)
             return (s)
         end saved

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             saved()
             i: int := 0
             while i < 300000 do
                 junk: string := int$unparse(i + 100000000)
                 i := i + 1
             end
             stream$putl(out, saved())
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "123456789\n");
    assert_eq!(code, Some(0));
}

#[test]
fn created_arrays_hold_their_filled_elements() {
    let (stdout, code) = build_and_run(
        "show = proc (out: stream, a: array[char])
             stream$puts(out, \"[\")
             stream$puts(out, string$ac2s(a))
             stream$putl(out, \"]\")
         end show

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             show(out, array[char]$fill(-1, 3, 'x'))
             show(out, array[char]$fill(1, 0, 'x'))
             show(out, array[char]$new())
             show(out, array[char]$create(5))
             show(out, array[char]$predict(1, 100))
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "[xxx]\n[]\n[]\n[]\n[]\n");
    assert_eq!(code, Some(0));
}

#[test]
fn stored_elements_of_each_type_are_fetched_back() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()

             ints: array[int] := array[int]$fill(-1, 3, 0)
             array[int]$store(ints, 0, -42)
             stream$puts(out, int$unparse(array[int]$bottom(ints)))
             stream$puts(out, \" \")
             stream$puts(out, int$unparse(array[int]$fetch(ints, 0)))
             stream$puts(out, \" \")
             stream$putl(out, int$unparse(array[int]$top(ints)))

             reals: array[real] := array[real]$fill(1, 2, 0.5)
             array[real]$store(reals, 2, 2.25)
             stream$puts(out, real$unparse(array[real]$bottom(reals)))
             stream$puts(out, \" \")
             stream$putl(out, real$unparse(array[real]$top(reals)))

             bools: array[bool] := array[bool]$fill(1, 2, false)
             array[bool]$store(bools, 2, true)
             if array[bool]$bottom(bools) then
                 stream$putl(out, \"bottom is true\")
             end
             if array[bool]$fetch(bools, 2) then
                 stream$putl(out, \"stored true\")
             end

             chars: array[char] := string$s2ac(\"cat\")
             array[char]$store(chars, 1, array[char]$top(chars))
             stream$putl(out, string$ac2s(chars))

             strings: array[string] := array[string]$fill(1, 2, \"x\")
             array[string]$store(strings, 1, \"first\")
             stream$putl(out, array[string]$fetch(strings, 1))

             nested: array[array[char]] := array[array[char]]$fill(1, 1, chars)
             array[char]$store(array[array[char]]$top(nested), 2, 'o')
             stream$putl(out, string$ac2s(chars))
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "0 -42 0\n.5 2.25\nstored true\ntat\nfirst\ntot\n");
    assert_eq!(code, Some(0));
}

#[test]
fn index_reads_evaluate_the_target_before_the_index() {
    let (stdout, code) = build_and_run(
        "make_array = proc(out: stream) returns (array[int])
             stream$putl(out, \"target\")
             return (array[int]$[-2: 5, 42, 6])
         end make_array

         pick_index = proc(out: stream) returns (int)
             stream$putl(out, \"index\")
             return (-1)
         end pick_index

         start_up = proc() returns (int)
             out: stream := stream$primary_output()
             xs: array[int] := array[int]$[2: 7, 9]
             m: array[array[int]] := array[array[int]]$[4: xs]
             stream$putl(out, int$unparse(xs[2]))
             stream$putl(out, int$unparse(m[4][3]))
             stream$putl(out, int$unparse(make_array(out)[pick_index(out)]))
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "7\n9\ntarget\nindex\n42\n");
    assert_eq!(code, Some(0));
}

#[test]
fn index_updates_evaluate_target_index_and_value_once_in_order() {
    let (stdout, code) = build_and_run(
        "pick_target = proc(out: stream, m: array[array[int]]) returns (array[int])
             stream$putl(out, \"target\")
             return (m[4])
         end pick_target

         pick_index = proc(out: stream) returns (int)
             stream$putl(out, \"index\")
             return (1)
         end pick_index

         pick_value = proc(out: stream) returns (int)
             stream$putl(out, \"value\")
             return (73)
         end pick_value

         start_up = proc() returns (int)
             out: stream := stream$primary_output()
             xs: array[int] := array[int]$[7, 9]
             m: array[array[int]] := array[array[int]]$[4: xs]
             flags: array[bool] := array[bool]$fill(1, 8, true)

             xs[1] := 42
             stream$putl(out, int$unparse(xs[1]))

             m[4][2] := 55
             stream$putl(out, int$unparse(m[4][2]))
             stream$putl(out, int$unparse(xs[2]))

             pick_target(out, m)[pick_index(out)] := pick_value(out)
             stream$putl(out, int$unparse(xs[1]))

             flags[1] := false
             if ~flags[1] & flags[2] then
                 stream$putl(out, \"bool stored\")
             end
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "42\n55\n55\ntarget\nindex\nvalue\n73\nbool stored\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn fetching_outside_the_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             a: array[int] := array[int]$fill(1, 2, 0)
             i: int := array[int]$fetch(a, 3)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("fetch: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn storing_outside_the_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             a: array[int] := array[int]$fill(1, 2, 0)
             a[3] := 42
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("store: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn fill_with_a_negative_size_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             n: int := 2 - 3
             a: array[int] := array[int]$fill(1, n, 0)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("fill: negative_size"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn arrays_grow_and_shrink_at_both_ends() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()

             word: array[char] := array[char]$['b', 'c']
             alias: array[char] := word
             array[char]$addh(alias, 'd')
             array[char]$addl(alias, 'a')
             stream$putl(out, string$ac2s(word))
             array[char]$trim(alias, 1, 2)
             stream$putl(out, string$ac2s(word))

             nums: array[int] := array[int]$[10, 20, 30]
             array[int]$addl(nums, 0)
             stream$puts(out, int$unparse(nums[0]))
             stream$puts(out, \" \")
             stream$putl(out, int$unparse(nums[1]))
             stream$putl(out, int$unparse(array[int]$reml(nums)))
             stream$putl(out, int$unparse(array[int]$remh(nums)))
             stream$putl(out, int$unparse(nums[2]))
             array[int]$set_low(nums, -5)
             stream$putl(out, int$unparse(nums[-5]))
             array[int]$trim(nums, -4, 5)
             stream$putl(out, int$unparse(array[int]$bottom(nums)))

             names: array[string] := array[string]$new()
             array[string]$addh(names, \"first\")
             array[string]$addl(names, \"zeroth\")
             stream$putl(out, array[string]$remh(names))
             stream$putl(out, array[string]$reml(names))

             big: array[int] := array[int]$new()
             i: int := 1
             while i <= 1000 do
                 array[int]$addh(big, i)
                 i := i + 1
             end
             stream$putl(out, int$unparse(array[int]$top(big)))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "abcd\nbc\n0 10\n0\n30\n20\n10\n20\nfirst\nzeroth\n1000\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn sequence_constructor_elements_are_evaluated_once_from_left_to_right() {
    let (stdout, code) = build_and_run(
        "note = proc(out: stream, label: string, value: int) returns (int)
             stream$putl(out, label)
             return (value)
         end note

         pass_along = proc(s: sequence[int]) returns (sequence[int])
             return (s)
         end pass_along

         start_up = proc() returns (int)
             out: stream := stream$primary_output()
             s: sequence[int] := pass_along(sequence[int]$[note(out, \"first\", 1),
                                                           note(out, \"second\", 2)])
             nested: sequence[sequence[int]] := sequence[sequence[int]]$[
                 sequence[int]$[note(out, \"inner\", 3)], s, sequence[int]$[]]
             letters: sequence[char] := sequence[char]$['a', 'b']
             stream$putl(out, \"done\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "first\nsecond\ninner\ndone\n");
    assert_eq!(code, Some(0));
}

#[test]
fn sequence_operations_make_new_sequences_and_leave_the_original_unchanged() {
    let (stdout, code) = build_and_run(
        "show = proc(out: stream, s: sequence[char])
             stream$putl(out, string$ac2s(sequence[char]$s2a(s)))
         end show

         start_up = proc() returns (int)
             out: stream := stream$primary_output()
             s: sequence[char] := sequence[char]$['b', 'c']
             t: sequence[char] := sequence[char]$addh(s, 'd')
             show(out, s)
             show(out, t)
             show(out, sequence[char]$addl(s, 'a') || sequence[char]$e2s('!'))
             show(out, sequence[char]$replace(t, 2, s[1]))
             show(out, sequence[char]$remh(sequence[char]$reml(t)))
             show(out, sequence[char]$subseq(t, 2, 9))
             stream$putl(out, int$unparse(sequence[char]$size(t)))

             a: array[string] := array[string]$[0: \"x\", \"y\"]
             names: sequence[string] := sequence[string]$a2s(a)
             a[0] := \"changed\"
             stream$putl(out, sequence[string]$bottom(names) || sequence[string]$top(names))
             if sequence[string]$empty(sequence[string]$new()) then
                 stream$putl(out, \"empty\")
             end
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "bc\nbcd\nabc!\nbbd\nc\ncd\n3\nxy\nempty\n");
    assert_eq!(code, Some(0));
}

#[test]
fn removing_from_an_empty_array_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             a: array[int] := array[int]$[7]
             i: int := array[int]$remh(a)
             i := array[int]$remh(a)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("remh: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn an_array_bound_overflow_is_a_failure_after_the_programs_output() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             stream$putl(stream$primary_output(), \"before\")
             a: array[char] := array[char]$fill(9223372036854775807, 2, 'x')
             return (0)
         end start_up\n",
    );
    assert_eq!(output.stdout, b"before\n");
    assert_eq!(output.stderr, b"failure: high bound overflow\n");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn real_operations_convert_and_split_reals() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()
             stream$putl(out, int$unparse(real$exponent(1.0e23)))
             stream$putl(out, real$unparse(real$mantissa(real$minus(250.0))))
             stream$putl(out, int$unparse(real$r2i(real$power(2.0, 0.5))))
             stream$putl(out, int$unparse(real$trunc(real$div(-7.0, 2.0))))
             stream$putl(out, real$unparse(real$i2r(-3)))
             return (0)
         end start_up\n",
    );
    // The real nearest 1e23 is a little below it, so its exponent is 22.
    assert_eq!(stdout, "22\n-2.5\n1\n-3\n-3.\n");
    assert_eq!(code, Some(0));
}

#[test]
fn negative_zero_is_written_as_zero() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()
             stream$putl(out, real$unparse(real$minus(0.0)))
             stream$putl(out, real$unparse(-0.0))
             stream$putl(out, real$unparse(-1.0 * 0.0))
             stream$putl(out, real$unparse(real$parse(\"-0.0\")))
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "0.\n0.\n0.\n0.\n");
    assert_eq!(code, Some(0));
}

#[test]
fn equates_split_reals_as_the_runtime_does() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             below = 1.0e23
             once = 0.3
             tiny = 2.2250738585072014e-308
             e = real$exponent(below)
             m_below = real$mantissa(below)
             m_once = real$mantissa(once)
             m_tiny = real$mantissa(tiny)
             out: stream := stream$primary_output()
             r: real := below
             stream$putl(out, int$unparse(e))
             stream$putl(out, int$unparse(real$exponent(r)))
             stream$putl(out, real$unparse(m_below))
             stream$putl(out, real$unparse(real$mantissa(r)))
             r := once
             stream$putl(out, real$unparse(m_once))
             stream$putl(out, real$unparse(real$mantissa(r)))
             r := tiny
             stream$putl(out, real$unparse(m_tiny))
             stream$putl(out, real$unparse(real$mantissa(r)))
             return (0)
         end start_up\n",
    );
    // Each equate is printed above the runtime's result for the same real.
    assert_eq!(
        stdout,
        "22\n22\n10.\n10.\n3.\n3.\n2.2250738585072014\n2.2250738585072014\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn equates_parse_and_unparse_reals_as_the_runtime_does() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             p_upper = real$parse(\"007.250E-3\")
             p_max = real$parse(\"1.7976931348623157e308\")
             u_fraction = real$unparse(-0.5)
             u_past_int = real$unparse(9223372036854775808.0)
             u_small = real$unparse(0.01)
             u_tie = real$unparse(1000000000000000.25)
             out: stream := stream$primary_output()
             s: string := \"007.250E-3\"
             stream$putl(out, real$unparse(p_upper))
             stream$putl(out, real$unparse(real$parse(s)))
             s := \"1.7976931348623157e308\"
             stream$putl(out, real$unparse(p_max))
             stream$putl(out, real$unparse(real$parse(s)))
             r: real := -0.5
             stream$putl(out, u_fraction)
             stream$putl(out, real$unparse(r))
             r := 9223372036854775808.0
             stream$putl(out, u_past_int)
             stream$putl(out, real$unparse(r))
             r := 0.01
             stream$putl(out, u_small)
             stream$putl(out, real$unparse(r))
             r := 1000000000000000.25
             stream$putl(out, u_tie)
             stream$putl(out, real$unparse(r))
             return (0)
         end start_up\n",
    );
    // Each equate is printed above the runtime's result for the same input.
    assert_eq!(
        stdout,
        "7.25e-003\n7.25e-003\n1.7976931348623157e308\n1.7976931348623157e308\n-.5\n-.5\n\
         9.223372036854776e018\n9.223372036854776e018\n1.e-002\n1.e-002\n\
         1000000000000000.2\n1000000000000000.2\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn the_exponent_of_zero_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             e: int := real$exponent(0.0)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("exponent: undefined"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn string_queries_count_bytes_and_find_the_first_match() {
    let (stdout, code) = build_and_run(
        "show = proc(out: stream, n: int)
             stream$puts(out, int$unparse(n))
             stream$puts(out, \" \")
         end show

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             nul: string := \"a\\000b\"
             show(out, string$size(nul))
             show(out, char$c2i(string$fetch(nul, 2)))
             show(out, char$c2i(nul[3]))
             show(out, string$size(\"\\303\\251\"))
             show(out, string$indexc('c', \"abcdec\"))
             show(out, string$indexc('z', \"abcde\"))
             show(out, string$indexs(\"de\", \"abcde\"))
             show(out, string$indexs(\"abcde\", \"cd\"))
             show(out, string$indexs(\"\", \"\"))
             if string$empty(\"\") cand ~string$empty(nul) then
                 stream$putl(out, \"empty\")
             end
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "3 0 98 2 3 0 4 0 1 empty\n");
    assert_eq!(code, Some(0));
}

#[test]
fn string_comparisons_order_bytes_as_unsigned_values() {
    let (stdout, code) = build_and_run(
        "show = proc(out: stream, b: bool)
             if b then stream$puts(out, \"T\") else stream$puts(out, \"F\") end
         end show

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             high: string := \"\\377\"
             nul: string := \"a\\000b\"
             show(out, \"a\" < high)
             show(out, high < \"a\")
             show(out, \"ab\" < \"abc\")
             show(out, \"abc\" < \"ab\")
             show(out, nul < \"a\\000c\")
             show(out, \"abc\" <= \"abc\")
             show(out, \"b\" >= \"abc\")
             show(out, \"\\303\\251\" > \"z\")
             show(out, nul = \"a\\000b\")
             show(out, nul = \"a\\000c\")
             show(out, \"a\" ~= \"a\\000\")
             show(out, \"b\" ~< \"a\")
             show(out, string$similar(int$unparse(12), string$copy(\"12\")))
             stream$putl(out, \"\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "TFTFTTTTTFTTT\n");
    assert_eq!(code, Some(0));
}

#[test]
fn fetching_a_string_outside_its_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             s: string := \"abc\"
             c: char := s[4]
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("fetch: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn string_construction_builds_new_strings() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             equate_s = string$c2s('e') || string$substr(\"hello\", 2, 10)
             out: stream := stream$primary_output()
             a: string := string$c2s('a')
             b: string := string$append(a, 'b')
             c: string := string$concat(b, \"cd\")
             d: string := c || \"ef\"
             stream$putl(out, a)
             stream$putl(out, b)
             stream$putl(out, c)
             stream$putl(out, d)
             stream$putl(out, string$rest(d, 3))
             stream$putl(out, \"[\" || string$rest(d, 7) || \"]\")
             stream$putl(out, \"[\" || string$rest(\"\", 1) || \"]\")
             stream$putl(out, string$substr(d, 2, 3))
             stream$putl(out, string$substr(d, 5, 100))
             stream$putl(out, \"[\" || string$substr(d, 7, 5) || \"]\")
             stream$putl(out, equate_s)
             nul: string := \"x\\000y\" || string$c2s('\\000')
             stream$putl(out, int$unparse(string$size(nul)))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "a\nab\nabcd\nabcdef\ncdef\n[]\n[]\nbcd\nef\n[]\neello\n4\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn rest_outside_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             s: string := string$rest(\"ab\", 4)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("rest: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn substr_outside_bounds_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             s: string := string$substr(\"ab\", 0, 1)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("substr: bounds"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn substr_with_negative_size_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             s: string := string$substr(\"ab\", 1, -1)
             return (0)
         end start_up\n",
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("substr: negative_size"), "{stderr}");
    assert!(!output.status.success());
}

#[test]
fn operators_evaluate_operands_once_left_to_right_and_short_circuit() {
    let (stdout, code) = build_and_run(
        "log_int = proc (tag: string, v: int) returns (int)
             stream$putl(stream$primary_output(), tag)
             return (v)
         end log_int

         log_str = proc (tag, v: string) returns (string)
             stream$putl(stream$primary_output(), tag)
             return (v)
         end log_str

         log_bool = proc (tag: string, v: bool) returns (bool)
             stream$putl(stream$primary_output(), tag)
             return (v)
         end log_bool

         bool_str = proc (b: bool) returns (string)
             if b then
                 return (\"true\")
             end
             return (\"false\")
         end bool_str

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             sum: int := log_int(\"L1\", 2) + log_int(\"R1\", 3)
             stream$putl(out, int$unparse(sum))
             nlt: bool := log_int(\"L2\", 4) ~< log_int(\"R2\", 4)
             stream$putl(out, bool_str(nlt))
             neq: bool := log_str(\"L3\", \"hi\") || log_str(\"R3\", \"!\") ~= log_str(\"R4\", \"bye\")
             stream$putl(out, bool_str(neq))
             cand_res: bool := log_bool(\"C1\", false) cand log_bool(\"C2\", true)
             stream$putl(out, bool_str(cand_res))
             cand_eval: bool := log_bool(\"C3\", true) cand log_bool(\"C4\", false)
             stream$putl(out, bool_str(cand_eval))
             cor_res: bool := log_bool(\"O1\", true) cor log_bool(\"O2\", false)
             stream$putl(out, bool_str(cor_res))
             cor_eval: bool := log_bool(\"O3\", false) cor log_bool(\"O4\", true)
             stream$putl(out, bool_str(cor_eval))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "L1\nR1\n5\nL2\nR2\ntrue\nL3\nR3\nR4\ntrue\nC1\nfalse\nC3\nC4\nfalse\nO1\ntrue\nO3\nO4\ntrue\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn record_and_struct_types_interoperate_across_reordered_fields_and_arrays() {
    let (stdout, code) = build_and_run(
        "point = record[x, y: int]
         info = struct[name: string, age: int]

         accept_point = proc (p: record[y: int, x: int]) returns (point)
             return (p)
         end accept_point

         accept_info = proc (s: struct[age: int, name: string]) returns (info)
             return (s)
         end accept_info

         pass_points = proc (xs: array[record[y: int, x: int]]) returns (point)
             return (array[point]$fetch(xs, 5))
         end pass_points

         pass_infos = proc (xs: array[info]) returns (info)
             return (array[struct[age: int, name: string]]$remh(xs))
         end pass_infos

         start_up = proc () returns (int)
             own p: point
             own s: info
             out: stream := stream$primary_output()
             points: array[point] := array[point]$fill(5, 2, p)
             infos: array[struct[age: int, name: string]] := array[info]$[s, s]
             p := accept_point(pass_points(points))
             s := accept_info(pass_infos(infos))
             array[point]$set_low(points, 10)
             p := points[11]
             stream$putl(out, \"ok\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "ok\n");
    assert_eq!(code, Some(0));
}

#[test]
fn record_and_struct_constructors_evaluate_in_source_order_and_once_per_name() {
    let (stdout, code) = build_and_run(
        "point = record[x, y: int]
         box = struct[origin: point, ok: bool, label: string]

         log_int = proc (tag: string, n: int) returns (int)
             stream$putl(stream$primary_output(), tag)
             return (n)
         end log_int

         next_val = proc () returns (int)
             own n: int := 0
             n := n + 1
             stream$putl(stream$primary_output(), \"next:\" || int$unparse(n))
             return (n)
         end next_val

         log_bool = proc (tag: string, b: bool) returns (bool)
             stream$putl(stream$primary_output(), tag)
             return (b)
         end log_bool

         start_up = proc () returns (int)
             own origin: point := point${x, y: 0}
             p: point := point${y: log_int(\"y\", 2), x: log_int(\"x\", 1)}
             q: point := point${x, y: next_val()}
             b: box := box${
                 label: \"done\",
                 ok: log_bool(\"c1\", true) cand log_bool(\"c2\", false),
                 origin: point${y: log_int(\"ny\", 4), x: log_int(\"nx\", 3)}
             }
             xs: array[point] := array[point]$[origin, p, q]
             ys: array[box] := array[box]$[b]
             stream$putl(stream$primary_output(), \"ok\")
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "y\nx\nnext:1\nnext:2\nc1\nc2\nny\nnx\nok\n");
    assert_eq!(code, Some(0));
}

#[test]
fn record_constructor_propagates_failure_before_later_fields() {
    let output = common::build_and_run(
        "point = record[x, y: int]

         fail_int = proc () returns (int)
             stream$putl(stream$primary_output(), \"before_fail\")
         end fail_int

         never_run = proc () returns (int)
             stream$putl(stream$primary_output(), \"after_fail\")
             return (1)
         end never_run

         start_up = proc () returns (int)
             p: point := point${y: fail_int(), x: never_run()}
             return (0)
         end start_up\n",
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "before_fail\n");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "failure: no return values\n"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn field_reads_load_every_component_type_regardless_of_field_order() {
    let (stdout, code) = build_and_run(
        "bag = record[z: string, y: real, out: stream, ch: char, empty: null, flag: bool, x: int]
         meta = struct[label: string, get_x: int, ok: bool, n: int]
         pair_yx = record[y, x: int]

         sum_pair_xy = proc (p: record[x, y: int]) returns (int)
             return (p.x * 10 + record[y, x: int]$get_y(p))
         end sum_pair_xy

         bool_text = proc (b: bool) returns (string)
             if b then
                 return (\"true\")
             end
             return (\"false\")
         end bool_text

         start_up = proc () returns (int)
             b: bag := bag${
                 x: -42,
                 flag: true,
                 empty: nil,
                 ch: 'Q',
                 out: stream$primary_output(),
                 y: 2.5,
                 z: \"hello\"
             }
             m: meta := meta${n: 9, ok: false, get_x: 77, label: \"struct\"}
             p: pair_yx := pair_yx${y: 4, x: 3}

             stream$putl(b.out, int$unparse(b.X))
             stream$putl(b.out, real$unparse(bag$get_y(b)))
             stream$putl(b.out, b.z)
             stream$putl(b.out, bool_text(b.flag))
             stream$putl(b.out, string$c2s(b.ch))
             stream$putl(b.out, bool_text(b.empty = nil))
             stream$putl(b.out, m.label || \":\" || int$unparse(m.get_x) || \":\" || bool_text(m.ok) || \":\" || int$unparse(meta$get_n(m)))
             stream$putl(b.out, int$unparse(sum_pair_xy(p)))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "-42\n2.5\nhello\ntrue\nQ\ntrue\nstruct:77:false:9\n34\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn field_reads_chain_with_indexing_calls_constructors_and_short_circuit() {
    let (stdout, code) = build_and_run(
        "point = record[y, x: int]
         holder = struct[xs: array[int], pt: point, ok: bool]
         outer = record[inner: holder]

         make_holder = proc (tag: string, ok: bool) returns (holder)
             stream$putl(stream$primary_output(), \"make:\" || tag)
             return (holder${ok: ok, pt: point${x: 11, y: 22}, xs: array[int]$[10, 20]})
         end make_holder

         log_int = proc (tag: string, n: int) returns (int)
             stream$putl(stream$primary_output(), tag)
             return (n)
         end log_int

         start_up = proc () returns (int)
             out: stream := stream$primary_output()

             % Receiver evaluated once; skipped short-circuit branches never run.
             v: int := make_holder(\"once\", true).pt.x
             stream$putl(out, \"v=\" || int$unparse(v))
             if false cand make_holder(\"skip_cand\", true).ok then
                 stream$putl(out, \"bad1\")
             end
             if true cor make_holder(\"skip_cor\", false).ok then
                 stream$putl(out, \"short_ok\")
             end

             % Mutating an array stored inside an immutable struct through a field read.
             h: holder := holder${xs: array[int]$[1, 2, 3], pt: point${y: 8, x: 5}, ok: true}
             h.xs[2] := 99
             o: outer := outer${inner: h}
             stream$putl(out, \"arr=\" || int$unparse(o.inner.xs[2]))
             stream$putl(out, \"nested=\" || int$unparse(o.inner.pt.y))

             % Left-to-right order through peeled receiver, index, and operator RHS.
             ordered: int := make_holder(\"lhs\", true).xs[log_int(\"idx\", 2)] + log_int(\"rhs\", 5)
             stream$putl(out, \"ordered=\" || int$unparse(ordered))

             % Inline constructor field read and loop over indexed record fields.
             stream$putl(out, \"ctor=\" || int$unparse(point${y: 7, x: 3}.x))
             ps: array[point] := array[point]$[point${x: 1, y: 10}, point${x: 2, y: 20}, point${x: 3, y: 30}]
             i: int := 1
             total: int := 0
             while i <= 3 do
                 total := total + ps[i].x + ps[i].y
                 i := i + 1
             end
             stream$putl(out, \"total=\" || int$unparse(total))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "make:once\nv=11\nshort_ok\narr=99\nnested=8\nmake:lhs\nidx\nrhs\nordered=25\nctor=3\ntotal=66\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn field_read_propagates_failure_from_receiver() {
    let output = common::build_and_run(
        "point = record[x, y: int]

         fail_point = proc () returns (point)
             stream$putl(stream$primary_output(), \"before_fail\")
         end fail_point

         start_up = proc () returns (int)
             v: int := fail_point().x
             stream$putl(stream$primary_output(), int$unparse(v))
             return (0)
         end start_up\n",
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "before_fail\n");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "failure: no return values\n"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn field_writes_update_every_component_type_and_share_record_identity() {
    let (stdout, code) = build_and_run(
        "pair = record[y, x: int]
         meta = struct[label: string]
         bag = record[
             z: string,
             y: real,
             out: stream,
             ch: char,
             empty: null,
             flag: bool,
             x: int,
             xs: array[int],
             pt: pair,
             info: meta,
             set_x: int
         ]

         bump_x = proc (p: record[x, y: int], delta: int)
             p.x := p.x + delta
         end bump_x

         bool_text = proc (b: bool) returns (string)
             if b then
                 return (\"true\")
             end
             return (\"false\")
         end bool_text

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             p: pair := pair${y: 2, x: 1}
             alias: pair := p
             b: bag := bag${
                 x: 10,
                 flag: true,
                 empty: nil,
                 ch: 'A',
                 out: out,
                 y: 1.5,
                 z: \"before\",
                 xs: array[int]$[1, 2],
                 pt: p,
                 info: meta${label: \"old\"},
                 set_x: 5
             }

             b.X := -42
             bag$set_y(b, 3.25)
             b.z := \"after\"
             b.flag := false
             b.ch := 'Z'
             b.empty := nil
             b.out := out
             b.xs := array[int]$[9, 8, 7]
             b.info := meta${label: \"new\"}
             b.set_x := 77
             b.pt := pair${x: 100, y: 200}

             % Mutating through an alias and a helper procedure shares the same record object.
             p.x := 50
             bump_x(alias, 7)

             stream$putl(b.out, int$unparse(b.x) || \":\" || real$unparse(b.y) || \":\" || b.z)
             stream$putl(b.out, bool_text(b.flag) || \":\" || string$c2s(b.ch) || \":\" || bool_text(b.empty = nil))
             stream$putl(b.out, int$unparse(b.xs[3]) || \":\" || b.info.label || \":\" || int$unparse(b.set_x))
             stream$putl(b.out, int$unparse(b.pt.x) || \",\" || int$unparse(b.pt.y))
             stream$putl(b.out, int$unparse(alias.x) || \",\" || int$unparse(p.y))

             % Flipping bool back to true verifies the byte slot stays clean across overwrites.
             b.flag := true
             stream$putl(b.out, bool_text(b.flag))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "-42:3.25:after\nfalse:Z:true\n7:new:77\n100,200\n57,2\ntrue\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn field_writes_preserve_left_to_right_order_and_chain_with_reads_and_indexing() {
    let (stdout, code) = build_and_run(
        "point = record[y, x: int]
         holder = struct[pt: point, xs: array[int]]
         outer = record[inner: holder, flag: bool]

         pick_point = proc (tag: string, p: point) returns (point)
             stream$putl(stream$primary_output(), \"lhs:\" || tag)
             return (p)
         end pick_point

         log_int = proc (tag: string, n: int) returns (int)
             stream$putl(stream$primary_output(), \"rhs:\" || tag)
             return (n)
         end log_int

         log_bool = proc (tag: string, v: bool) returns (bool)
             stream$putl(stream$primary_output(), \"bool:\" || tag)
             return (v)
         end log_bool

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             p: point := point${x: 1, y: 2}
             h: holder := holder${pt: p, xs: array[int]$[10, 20, 30]}
             o: outer := outer${inner: h, flag: false}

             % Target is evaluated before RHS, once each.
             pick_point(\"first\", p).x := log_int(\"second\", 42)
             stream$putl(out, \"px=\" || int$unparse(p.x))

             % Chained write through a struct into its mutable record component.
             o.inner.pt.y := o.inner.pt.x + 8
             stream$putl(out, \"py=\" || int$unparse(p.y))

             % Non-record component update: `a.low := 5` desugars to `array[int]$set_low(a, 5)`.
             o.inner.xs.low := 5
             stream$putl(out, \"xs5=\" || int$unparse(o.inner.xs[5]) || \",xs7=\" || int$unparse(o.inner.xs[7]))

             % Short-circuit RHS skips its second operand.
             o.flag := false cand log_bool(\"skip_cand\", true)
             if o.flag then
                 stream$putl(out, \"bad_cand\")
             end
             o.flag := true cor log_bool(\"skip_cor\", false)
             if o.flag then
                 stream$putl(out, \"cor_ok\")
             end

             % Indexed record updates inside a loop.
             ps: array[point] := array[point]$[point${x: 0, y: 1}, point${x: 0, y: 2}, point${x: 0, y: 3}]
             i: int := 1
             while i <= 3 do
                 ps[i].x := ps[i].y * 10
                 i := i + 1
             end
             stream$putl(out, \"sum=\" || int$unparse(ps[1].x + ps[2].x + ps[3].x))
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "lhs:first\nrhs:second\npx=42\npy=50\nxs5=10,xs7=30\ncor_ok\nsum=60\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn field_write_propagates_failure_from_receiver_without_evaluating_rhs() {
    let output = common::build_and_run(
        "point = record[x, y: int]

         fail_point = proc () returns (point)
             stream$putl(stream$primary_output(), \"receiver_failed\")
         end fail_point

         rhs_value = proc () returns (int)
             stream$putl(stream$primary_output(), \"rhs_should_not_run\")
             return (99)
         end rhs_value

         start_up = proc () returns (int)
             fail_point().x := rhs_value()
             return (0)
         end start_up\n",
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "receiver_failed\n"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "failure: no return values\n"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn field_write_propagates_failure_from_rhs_after_evaluating_receiver() {
    let output = common::build_and_run(
        "point = record[x, y: int]

         pick_point = proc (p: point) returns (point)
             stream$putl(stream$primary_output(), \"receiver_ran\")
             return (p)
         end pick_point

         fail_int = proc () returns (int)
             stream$putl(stream$primary_output(), \"rhs_failed\")
         end fail_int

         start_up = proc () returns (int)
             p: point := point${x: 1, y: 2}
             pick_point(p).x := fail_int()
             stream$putl(stream$primary_output(), \"after_fail_should_not_run\")
             return (0)
         end start_up\n",
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "receiver_ran\nrhs_failed\n"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "failure: no return values\n"
    );
    assert_eq!(output.status.code(), Some(1));
}
