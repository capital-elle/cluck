use super::build_and_run;

#[test]
fn assignment_preserves_variant_identity_and_wrong_tag_is_catchable() {
    let (_, code) = build_and_run(
        r#"cell = variant[text: string, empty: null, n: real]
           choice = oneof[n: real, text: string, empty: null]
           start_up = proc() returns (int)
               v: cell := cell$make_empty(nil)
               alias: cell := v
               c: choice := choice$make_n(2.5)
               cell$v_gets_o(v, c)
               if ~cell$is_n(alias) cor cell$value_n(alias) ~= 2.5 then return (1) end
               w: cell := cell$make_text("hello")
               cell$v_gets_v(v, w)
               cell$v_gets_v(v, v)
               cell$change_empty(w, nil)
               if v = w cor v ~= alias cor cell$value_text(alias) ~= "hello" then return (2) end
               if cell$is_n(w) cand cell$value_n(w) > 0.0 then return (3) end
               cell$change_n(w, cell$value_n(v))
                   except when wrong_tag: return (0) end
               return (4)
           end start_up"#,
    );
    assert_eq!(code, Some(0));
}

#[test]
fn comparison_and_copy_dispatch_only_to_the_active_payload() {
    let (_, code) = build_and_run(
        r#"box = record[x: int]
           choice = oneof[item: box, flag: bool]
           cell = variant[data: choice, other: choice]
           start_up = proc() returns (int)
               b: box := box${x: 42}
               c: choice := choice$make_item(b)
               if c ~= choice$make_item(b) cor c = choice$make_flag(true) then return (1) end
               v: cell := cell$make_data(c)
               xs: array[cell] := array[cell]$[v, cell$copy(v)]
               if xs[1] = xs[2] cor ~cell$similar(v, xs[2]) then return (2) end
               d: choice := cell$value_data(xs[2])
               if d = c cor ~choice$similar(d, c) then return (3) end
               shared: cell := cell$make_other(d)
               cell$v_gets_v(shared, v)
               b.x := 9
               if choice$value_item(cell$value_data(shared)).x ~= 9 then return (6) end
               if cell$similar(v, xs[2]) cor choice$value_item(d).x ~= 42 then return (4) end
               cell$change_other(v, d)
               if cell$similar(v, xs[2]) then return (5) end
               return (0)
           end start_up"#,
    );
    assert_eq!(code, Some(0));
}

#[test]
fn uncaught_wrong_tag_stops_before_decoding_the_payload() {
    let output = crate::common::build_and_run(
        "choice = oneof[text: string, n: int]
         start_up = proc()
             c: choice := choice$make_n(42)
             stream$putl(stream$primary_output(), choice$value_text(c))
         end start_up",
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stderr, b"failure: unhandled exception: wrong_tag\n");
}

#[test]
fn conversions_and_shallow_copy_share_the_record_but_keep_independent_tags() {
    let (_, code) = build_and_run(
        r#"box = record[x: int]
           choice = oneof[item: box, other: box, count: int]
           cell = variant[count: int, other: box, item: box]
           start_up = proc() returns (int)
               b: box := box${x: 42}
               c: choice := choice$make_item(b)
               v: cell := choice$o2v(c)
               w: cell := cell$copy1(v)
               if v = choice$o2v(c) cor v = w cor ~cell$similar1(v, w) then return (1) end
               deep: cell := cell$copy(v)
               if ~cell$similar(v, deep) cor cell$similar1(v, deep) then return (2) end
               if cell$similar1(v, cell$make_other(b)) then return (3) end
               saved: choice := choice$v2o(v)
               cell$change_count(v, -7)
               b.x := 9
               if choice$value_item(c).x ~= 9 cor choice$value_item(saved).x ~= 9 then return (4) end
               if cell$value_item(w).x ~= 9 cor cell$value_item(deep).x ~= 42 then return (5) end
               if ~cell$similar1(choice$o2v(choice$v2o(v)), cell$make_count(-7)) then return (6) end
               return (0)
           end start_up"#,
    );
    assert_eq!(code, Some(0));
}

#[test]
fn similar1_uses_nested_equality_without_requiring_copy_or_similar() {
    let (_, code) = build_and_run(
        r#"sink = record[out: stream]
           wrapped = oneof[log: sink]
           choice = oneof[data: wrapped]
           cell = variant[data: wrapped]
           start_up = proc() returns (int)
               s: sink := sink${out: stream$primary_output()}
               v: cell := cell$make_data(wrapped$make_log(s))
               c: choice := choice$v2o(cell$copy1(v))
               w: cell := cell$make_data(wrapped$make_log(s))
               if ~cell$similar1(choice$o2v(c), w) then return (1) end
               return (0)
           end start_up"#,
    );
    assert_eq!(code, Some(0));
}

#[test]
fn tagcase_selects_the_arm_by_canonical_tag_and_binds_its_value() {
    // Declaration order, canonical (alphabetical) order and arm order all differ, so an arm
    // keyed by source position would pick the wrong body.
    let (_, code) = build_and_run(
        r#"shape = oneof[square: int, circle: real, dot, none: null]
           describe = proc(s: shape) returns (int)
               n: int := 0
               tagcase s
                   tag none, dot: n := 1
                   tag circle (r: real): if r > 1.5 then n := 20 else n := 2 end
                   tag square (w: int): n := 300 + w
               end
               return (n + 1000)
           end describe
           start_up = proc() returns (int)
               if describe(shape$make_none(nil)) ~= 1001 then return (1) end
               if describe(shape$make_dot(nil)) ~= 1001 then return (2) end
               if describe(shape$make_circle(2.5)) ~= 1020 then return (3) end
               if describe(shape$make_square(7)) ~= 1307 then return (4) end
               return (0)
           end start_up"#,
    );
    assert_eq!(code, Some(0));
}

#[test]
fn tagcase_reads_its_subject_once_and_composes_with_control_flow() {
    let (_, code) = build_and_run(
        r#"cell = variant[n: int, text: string]
           counter = record[calls: int]
           pick = proc(k: counter, v: cell) returns (cell)
               k.calls := k.calls + 1
               return (v)
           end pick
           name = proc(v: cell) returns (string)
               tagcase v
                   tag n: return ("number")
                   tag text (s: string): return (s)
               end
           end name
           start_up = proc() returns (int)
               k: counter := counter${calls: 0}
               v: cell := cell$make_n(5)
               tagcase pick(k, v)
                   tag n (x: int):
                       cell$change_text(v, "changed")
                       if x ~= 5 then return (1) end
                   tag text: return (2)
               end
               if k.calls ~= 1 cor name(v) ~= "changed" then return (3) end
               total: int := 0
               i: int := 0
               while true do
                   i := i + 1
                   if int$mod(i, 2) = 0 then cell$change_n(v, i) else cell$change_text(v, "odd") end
                   tagcase v
                       tag n (x: int):
                           if x > 6 then break end
                           total := total + x
                       tag text:
                           continue
                   end
               end
               if total ~= 2 + 4 + 6 then return (4) end
               tagcase v
                   tag n: if cell$value_text(v) = "never" then return (7) end
                   tag text: return (5)
               end except when wrong_tag: return (0) end
               return (6)
           end start_up"#,
    );
    assert_eq!(code, Some(0));
}

#[test]
fn tagcase_arms_can_yield_inside_a_for_body() {
    let (_, code) = build_and_run(
        r#"cell = variant[n: int, text: string]
           numbers = iter(xs: array[cell]) yields (int)
               for c: cell in array[cell]$elements(xs) do
                   tagcase c
                       tag n (x: int): yield (x)
                       tag text:
                   end
               end
           end numbers
           start_up = proc() returns (int)
               xs: array[cell] := array[cell]$[cell$make_n(1), cell$make_text("a"), cell$make_n(40)]
               total: int := 0
               for x: int in numbers(xs) do
                   total := total + x
               end
               return (total)
           end start_up"#,
    );
    assert_eq!(code, Some(41));
}

#[test]
fn tagcase_others_runs_for_every_tag_without_an_arm() {
    // The arms name tags that sit between the uncovered ones in canonical order, so a default
    // keyed to the wrong tags would send some object to the wrong body.
    let (_, code) = build_and_run(
        r#"shape = oneof[square: int, circle: real, dot, none: null, line: int]
           describe = proc(s: shape) returns (int)
               n: int := 0
               tagcase s
                   tag none: n := 1
                   tag line (k: int): n := 20 + k
                   others: n := 300
               end
               return (n)
           end describe
           start_up = proc() returns (int)
               if describe(shape$make_none(nil)) ~= 1 then return (1) end
               if describe(shape$make_line(4)) ~= 24 then return (2) end
               if describe(shape$make_square(7)) ~= 300 then return (3) end
               if describe(shape$make_circle(2.5)) ~= 300 then return (4) end
               if describe(shape$make_dot(nil)) ~= 300 then return (5) end
               return (0)
           end start_up"#,
    );
    assert_eq!(code, Some(0));
}

#[test]
fn tagcase_others_composes_with_return_and_loop_control() {
    let (_, code) = build_and_run(
        r#"cell = variant[n: int, text: string, empty: null]
           first_text = proc(xs: array[cell]) returns (string)
               for c: cell in array[cell]$elements(xs) do
                   tagcase c
                       tag n (x: int): if x < 0 then break end
                       others:
                           if cell$is_empty(c) then continue end
                           return (cell$value_text(c))
                   end
               end
               return ("none")
           end first_text
           start_up = proc() returns (int)
               xs: array[cell] := array[cell]$[cell$make_empty(nil), cell$make_n(1), cell$make_text("hi")]
               if first_text(xs) ~= "hi" then return (1) end
               ys: array[cell] := array[cell]$[cell$make_n(-1), cell$make_text("late")]
               if first_text(ys) ~= "none" then return (2) end
               return (0)
           end start_up"#,
    );
    assert_eq!(code, Some(0));
}
