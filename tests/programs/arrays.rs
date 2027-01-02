//! Arrays and sequences.

use super::build_and_run;

#[test]
fn array_queries_follow_changes_to_the_bounds() {
    let (stdout, code) = build_and_run(
        "start_up = proc () returns (int)
             a: array[char] := array[char]$create(-3)
             if ~array[char]$empty(a) then return (1) end
             if array[char]$high(a) ~= -4 then return (2) end
             array[char]$addl(a, 'x')
             array[char]$addh(a, 'y')
             if array[char]$empty(a) then return (3) end
             if array[char]$low(a) ~= -4 then return (4) end
             if array[char]$high(a) ~= -3 then return (5) end
             if array[char]$size(a) ~= 2 then return (6) end
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "");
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
fn collection_copies_and_comparisons_use_the_element_operation() {
    let (stdout, code) = build_and_run(
        "duplicate = proc [t: type] (a: array[t]) returns (array[t])
             where t has copy: proctype (t) returns (t)
             return (array[t]$copy(a))
         end duplicate

         start_up = proc () returns (int)
             inner = array[char]
             outer = array[inner]
             seq = sequence[inner]
             x: inner := inner$fill(1, 1, 'a')
             a: outer := outer$fill(-2, 2, x)
             b: outer := outer$copy1(a)
             c: outer := duplicate[inner](a)
             if a = b cor a ~= a cor ~outer$similar1(a, b) then return (1) end
             if ~outer$similar(a, c) cor outer$similar1(a, c) then return (2) end
             c[-2][1] := 'z'
             if x[1] ~= 'a' cor c[-1][1] ~= 'a' cor outer$similar(a, c) then return (3) end
             outer$set_low(b, 1)
             if outer$similar(a, b) cor outer$low(a) ~= -2 then return (4) end
             s: seq := seq$fill_copy(2, x)
             t: seq := seq$copy(s)
             if s = t cor ~seq$similar(s, t) cor s[1] = s[2] then return (5) end
             s[1][1] := 'b'
             if t[1][1] ~= 'a' cor x[1] ~= 'a' then return (6) end
             s := seq$fill_copy(-1, x)
                 except when negative_size: return (0) end
             return (7)
         end start_up\n",
    );
    assert_eq!(stdout, "");
    assert_eq!(code, Some(0));
}

#[test]
fn comparison_refetches_after_an_element_changes_the_array() {
    let program = r#"
        items = array[item]
        item = cluster is make, similar
            rep = int
            make = proc (x: int) returns (cvt) return (x) end make
            similar = proc (x, y: cvt) returns (bool)
                items$trim(current(), 1, 1)
                return (x = y)
            end similar
        end item
        current = proc () returns (items)
            own a: items := items$fill(1, 2, item$make(1))
            return (a)
        end current
        start_up = proc () returns (int)
            a: items := current()
            items$similar(a, a)
                except when failure (msg: string):
                    if msg = "unhandled exception: bounds" then return (42) end
                end
            return (1)
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(42));
}

#[test]
fn fill_copy_checks_size_before_copy_and_defers_overflow() {
    let program = r#"
        item = cluster is make, copy
            rep = int
            make = proc () returns (cvt) return (0) end make
            copy = proc (x: cvt) returns (cvt)
                signal failure("copy failed")
            end copy
        end item
        start_up = proc () returns (int)
            x: item := item$make()
            begin
                array[item]$fill_copy(1, -1, x)
                return (2)
            end except when negative_size: end
            array[item]$fill_copy(1, 0, x)
            begin
                array[item]$fill_copy(9223372036854775807, 2, x)
                return (3)
            end except when failure (msg: string):
                if msg ~= "copy failed" then return (4) end
            end
            sequence[item]$fill_copy(9223372036854775807, x)
                except when failure (msg: string):
                    if msg = "copy failed" then return (42) end
                end
            return (1)
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(42));
}

#[test]
fn array_fill_copy_preserves_low_and_copies_each_row_independently() {
    let program = r#"
        start_up = proc () returns (int)
            row = array[char]
            rows = array[row]
            x: row := row$['a']
            a: rows := rows$fill_copy(-2, 2, x)
            a[-2][1] := 'z'
            if x[1] ~= 'a' cor a[-1][1] ~= 'a' cor a[-1] = x then return (1) end
            empty: rows := rows$fill_copy(-3, 0, x)
            if ~rows$empty(empty) cor rows$low(empty) ~= -3 then return (2) end
            return (0)
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(0));
}

#[test]
fn constructors_at_the_smallest_int_evaluate_bounds_and_elements_once_in_order() {
    let (stdout, code) = build_and_run(
        r#"mark = proc (label: string, value: int) returns (int)
               stream$puts(stream$primary_output(), label)
               return (value)
           end mark

           start_up = proc () returns (int)
               min: int := -9223372036854775807 - 1
               one: array[bool] := array[bool]$[min: true]
               if array[bool]$high(one) ~= min cor ~one[min] then return (1) end
               a: array[int] := array[int]$[mark("L", min): mark("A", 7), mark("B", 9)]
               if array[int]$high(a) ~= min + 1 then return (2) end
               if a[min] ~= 7 cor a[min + 1] ~= 9 then return (3) end
               return (0)
           end start_up
        "#,
    );
    assert_eq!(stdout, "LAB");
    assert_eq!(code, Some(0));
}
