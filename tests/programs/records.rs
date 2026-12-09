//! Records and structs: constructors, field reads and field writes.

use super::build_and_run;
use crate::common;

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

#[test]
fn record_equal_is_identity_and_copy1_is_a_shallow_copy() {
    let (stdout, code) = build_and_run(
        "point = record[x, y: int]
         boxed = record[corner: point, name: string]

         show = proc (tag: string, b: bool)
             if b then
                 stream$putl(stream$primary_output(), tag || \": yes\")
             else
                 stream$putl(stream$primary_output(), tag || \": no\")
             end
         end show

         start_up = proc () returns (int)
             p: point := point${x: 1, y: 2}
             q: point := p
             c: point := point$copy1(p)
             show(\"alias\", p = q)
             show(\"copy\", p = c)
             show(\"not copy\", p ~= c)
             c.x := 10
             show(\"original kept\", p.x = 1)
             b: boxed := boxed${corner: p, name: \"b\"}
             d: boxed := boxed$copy1(b)
             d.corner.y := 20
             show(\"corner shared\", b.corner.y = 20)
             d.name := \"d\"
             show(\"name kept\", b.name = \"b\")
             return (0)
         end start_up\n",
    );
    assert_eq!(
        stdout,
        "alias: yes\ncopy: no\nnot copy: yes\noriginal kept: yes\ncorner shared: yes\n\
         name kept: yes\n"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn struct_replace_s2r_and_r2s_make_new_objects() {
    let (stdout, code) = build_and_run(
        "label = struct[text: string, size: int, big: bool]

         show = proc (s: label)
             line: string := s.text || \" \" || int$unparse(s.size)
             if s.big then
                 line := line || \" big\"
             end
             stream$putl(stream$primary_output(), line)
         end show

         start_up = proc () returns (int)
             s: label := label${text: \"a\", size: 1, big: false}
             t: label := label$replace_big(label$replace_size(s, 5), true)
             show(s)
             show(t)
             r: record[big: bool, size: int, text: string] := label$s2r(t)
             r.text := \"b\"
             show(t)
             u: label := label$r2s(r)
             r.size := 9
             show(u)
             show(label$r2s(r))
             return (0)
         end start_up\n",
    );
    assert_eq!(stdout, "a 1\na 5 big\na 5 big\nb 5 big\nb 9 big\n");
    assert_eq!(code, Some(0));
}
