//! Constant and type equates, in routines, modules and signatures.

use std::fs;
use std::process::Command;

use super::{build_and_run, stdout_and_exit_code};
use crate::common;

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
fn module_equates_apply_from_where_they_appear_to_the_end_of_the_file() {
    let (stdout, code) = build_and_run(
        "base = 40

         early = proc () returns (int)
             step: int := 1
             return (base + step)
         end early

         step = base + 2
         word = string

         labels = iter () yields (word)
             yield (\"a\")
             yield (\"b\")
         end labels

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             for w: word in labels() do
                 stream$puts(out, w)
             end
             stream$putl(out, int$unparse(early()))
             return (step)
         end start_up\n",
    );
    assert_eq!(stdout, "ab41\n");
    assert_eq!(code, Some(42));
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
        "7.25e-003\n7.25e-003\n1.7976931348623157e+308\n1.7976931348623157e+308\n-.5\n-.5\n\
         9.223372036854776e+018\n9.223372036854776e+018\n1.e-002\n1.e-002\n\
         1000000000000000.2\n1000000000000000.2\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn sequence_equates_are_folded_at_compile_time() {
    let (stdout, code) = build_and_run(
        "count = proc (s: sequence[int]) returns (int)
             return (sequence[int]$size(s))
         end count

         start_up = proc () returns (int)
             empty_seq = sequence[int]$new()
             base = sequence[int]$[10, 20, 30]
             grown = sequence[int]$addh(base, 40)
             slice = sequence[int]$subseq(grown, 2, 2)
             nested = sequence[sequence[int]]$[sequence[int]$[1, 2], grown]
             base_size = sequence[int]$size(base)
             base_elem = base[2]
             grown_top = sequence[int]$top(grown)
             slice_size = sequence[int]$size(slice)
             nested_elem = nested[2][3]
             empty_size = sequence[int]$size(empty_seq)
             out: stream := stream$primary_output()
             stream$putl(out, int$unparse(base_size))
             stream$putl(out, int$unparse(base_elem))
             stream$putl(out, int$unparse(grown_top))
             stream$putl(out, int$unparse(slice_size))
             stream$putl(out, int$unparse(nested_elem))
             stream$putl(out, int$unparse(empty_size))
             stream$putl(out, int$unparse(count(grown)))
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "3\n20\n40\n2\n30\n0\n4\n");
    assert_eq!(code, Some(0));
}

#[test]
fn string_and_sequence_conversions_are_folded_as_the_runtime_does() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             source = \"a\\000\\377z\"
             letters = string$s2sc(source)
             text = string$sc2s(letters)
             given: string := source
             from_run_time: sequence[char] := string$s2sc(given)
             out: stream := stream$primary_output()
             if letters = from_run_time cand text = string$sc2s(from_run_time) then
                 stream$putl(out, \"same\")
             end
             return (char$c2i(letters[3]) - string$size(text))
         end start_up\n",
    );
    assert_eq!(stdout, "same\n");
    assert_eq!(code, Some(251));
}

#[test]
fn equated_oneofs_keep_their_tags_and_nested_payloads() {
    let (stdout, code) = build_and_run(
        r#"choice = oneof[text: string, empty: null, data: record[x: int]]
           wrapper = oneof[wrapped: choice, count: int]
           missing = choice$make_empty(nil)
           message = wrapper$make_wrapped(choice$make_text("cl" || "uck"))
           read = proc(w: wrapper) returns (string)
               return (choice$value_text(wrapper$value_wrapped(w)))
           end read

           start_up = proc() returns (int)
               messages = sequence[wrapper]$[wrapper$copy(message)]
               same = messages[1] = wrapper$make_wrapped(choice$make_text("cluck"))
               xs: sequence[wrapper] := messages
               if ~same cor ~choice$is_empty(missing) then return (1) end
               stream$putl(stream$primary_output(), read(xs[1]))
               return (0)
           end start_up"#,
    );
    assert_eq!(stdout, "cluck\n");
    assert_eq!(code, Some(0));
}

#[test]
fn struct_equates_are_folded_at_compile_time() {
    let (stdout, code) = build_and_run(
        r#"point = struct[x, y: int]
           place = struct[name: string, at: point, tags: sequence[string]]
           origin = point${x, y: 0}
           east = point$replace_x(origin, 1)
           home = place${name: "home", at: east, tags: sequence[string]$["a", "b"]}
           moved = place$replace_at(home, point$replace_y(home.at, 7))

           make = proc(x, y: int) returns (point)
               return (point${x: x, y: y})
           end make

           start_up = proc() returns (int)
               out: stream := stream$primary_output()
               stream$putl(out, int$unparse(east.x))
               stream$putl(out, moved.name || int$unparse(moved.at.x) || int$unparse(moved.at.y))
               stream$putl(out, moved.tags[2])
               if east ~= make(1, 0) cor home.at = moved.at then return (1) end
               return (0)
           end start_up"#,
    );
    assert_eq!(stdout, "1\nhome17\nb\n");
    assert_eq!(code, Some(0));
}

#[test]
fn equated_routines_behave_like_their_names() {
    let (stdout, code) = build_and_run(
        r#"pt = proctype (int) returns (int)
           grow = double
           quot = int$div

           start_up = proc () returns (int)
               bump = counter$bump
               table = sequence[pt]$[grow, counter$read]
               out: stream := stream$primary_output()
               saved: pt := double
               if saved ~= grow cor ~pt$equal(table[1], double) then return (1) end
               stream$putl(out, int$unparse(table[1](grow(5))))
               stream$putl(out, int$unparse(table[2](bump(bump(3)))))
               stream$putl(out, int$unparse(quot(7, 2)))
               stream$putl(out, int$unparse(quot(1, 0)))
                   except when zero_divide: stream$putl(out, "zero_divide") end
               return (0)
           end start_up

           double = proc (n: int) returns (int)
               return (n * 2)
           end double

           counter = cluster is bump, read
               rep = int
               step = add_one
               bump = proc (n: int) returns (int)
                   return (step(n))
               end bump
               read = proc (n: int) returns (int)
                   return (n)
               end read
               add_one = proc (n: int) returns (int)
                   return (n + 1)
               end add_one
           end counter"#,
    );
    assert_eq!(stdout, "20\n5\n3\nzero_divide\n");
    assert_eq!(code, Some(0));
}

#[test]
fn equated_routines_from_other_files_are_declared() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "table = sequence[proctype (int) returns (int)]$[double]
         start_up = proc () returns (int)
             read = number$read
             return (read(table[1](21)))
         end start_up\n",
    )
    .unwrap();
    fs::write(
        dir.join("ops.clu"),
        "double = proc (n: int) returns (int)
             return (n * 2)
         end double
         number = cluster is read
             rep = int
             read = proc (n: int) returns (int)
                 return (n)
             end read
         end number\n",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "ops.clu"], &[]))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(output), (String::new(), Some(42)));
}
