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
