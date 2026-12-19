use std::fs;
use std::process::Command;

use super::{build_and_run, common, stdout_and_exit_code};

#[test]
fn list_comparison_reuses_the_tail_operation_and_stops_at_the_first_difference() {
    let list = include_str!("../../src/semantic/test_inputs/good/where_list.clu");
    let program = r#"
        item = cluster is make, similar
            rep = int
            make = proc (n: int) returns (cvt) return (n) end make
            similar = proc (a,b: cvt) returns (bool)
                if a = 0 then signal failure("reached zero") end
                return (a = b)
            end similar
        end item
        start_up = proc () returns (int)
            l = list[item]
            e: l := l$empty()
            a: l := l$cons(item$make(1), e)
            b: l := l$cons(item$make(2), e)
            if ~l$similar(a, l$cons(item$make(1), e)) then return (1) end
            if l$similar(a, e) then return (2) end
            if l$similar(l$cons(item$make(3), a), l$cons(item$make(3), b)) then return (3) end
            z: l := l$cons(item$make(0), e)
            if l$similar(l$cons(item$make(1), z), l$cons(item$make(2), z)) then return (4) end
            l$similar(l$cons(item$make(1), z), l$cons(item$make(1), z))
                except when failure (msg: string):
                    if msg = "reached zero" then return (42) end
                end
            return (5)
        end start_up
    "#;
    assert_eq!(build_and_run(&[list, program].concat()).1, Some(42));
}

#[test]
fn copy_reenters_with_a_mutable_alias_and_preserves_the_original_fields() {
    let program = r#"
        pair = record[a: hook, b: char]
        hook = cluster is make, copy
            rep = proctype ()
            make = proc (f: rep) returns (cvt) return (f) end make
            copy = proc (f: cvt) returns (cvt) f() return (f) end copy
        end hook
        noop = proc () end noop
        mutate = proc ()
            current().b := 'x'
            pair$copy(pair${a: hook$make(noop), b: 'z'})
        end mutate
        current = proc () returns (pair)
            own value: pair := pair${a: hook$make(mutate), b: '\377'}
            return (value)
        end current
        start_up = proc () returns (int)
            p: pair := pair$copy(current())
            if p.b = '\377' cand current().b = 'x' then return (42) end
            return (1)
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(42));
}

#[test]
fn required_slots_survive_loop_capture_and_constant_substitution() {
    let program = r#"
        value = cluster is test
            rep = int
            test = proc [n: int] () returns (int) return (n) end test
        end value
        wrap = cluster [t: type] is run where t has test[1]: proctype () returns (int)
            rep = int
            run = proc [n: int] () returns (int) where t has test[n]: proctype () returns (int)
                for i: int in int$from_to(1, 1) do
                    if (t$test[1] = t$test[n]) ~= (n = 1) then return (0) end
                    return (t$test[1]() + t$test[n]())
                end
                return (0)
            end run
        end wrap
        start_up = proc () returns (int)
            if wrap[value]$run[1]() ~= 2 then return (1) end
            return (wrap[value]$run[41]())
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(42));
}

#[test]
fn constructed_operations_have_one_identity_across_objects() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("other.clu"),
        r#"
        fetcher = proc [t: type] () returns (proctype (array[t],int) returns (t) signals (bounds))
            return (array[t]$fetch)
        end fetcher
        equal = proc [t: type] () returns (proctype (t,t) returns (bool))
            where t has equal: proctype (t,t) returns (bool)
            return (t$equal)
        end equal
        forward = proc [t: type] () returns (proctype (struct[a:t],struct[a:t]) returns (bool))
            where t has equal: proctype (t,t) returns (bool)
            return (equal[struct[a:t]]())
        end forward
    "#,
    )
    .unwrap();
    fs::write(
        dir.join("main.clu"),
        r#"
        start_up = proc () returns (int)
            a = array[char]
            s = struct[a:char]
            r = record[a,b:char]
            if r$get_a = r$get_b then return (1) end
            if fetcher[char]() ~= a$fetch then return (2) end
            if fetcher[char]()(a$['\377'],1) ~= '\377' then return (3) end
            if forward[char]() ~= s$equal then return (4) end
            if forward[char]()(s${a:'a'},s${a:'b'}) then return (5) end
            return (42)
        end start_up
    "#,
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "other.clu"], &[]))
        .output()
        .unwrap();
    assert_eq!(stdout_and_exit_code(output).1, Some(42));
}

#[test]
fn separate_compilation_agrees_on_slots_and_rejects_a_changed_signal_payload() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("choose.clu"),
        r#"
        choose = proc [t: type, n: int] (a,b:t) returns (t)
            where t has lt: proctype (t,t) returns (bool),
                        check[n], check[1]: proctype (t) signals (bad(int), other)
            t$check[n](a)
            if a < b then return (b) end
            return (a)
        end choose
    "#,
    )
    .unwrap();
    let compiled = Command::new(env!("CARGO_BIN_EXE_cluck"))
        .current_dir(dir)
        .args(["compile", "choose.clu"])
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let spec = r#"
        choose = proc [u: type, m: int] (a,b:u) returns (u)
            where u has check[1], check[m]: proctype (u) signals (other, bad(int)),
                        lt: proctype (u,u) returns (bool)
        end choose
    "#;
    let main = r#"
        number = cluster is make, read, lt, check
            rep = int
            make = proc (x:int) returns (cvt) return (x) end make
            read = proc (x:cvt) returns (int) return (x) end read
            lt = proc (a,b:cvt) returns (bool) return (a < b) end lt
            check = proc [n:int] (a:cvt) signals (bad(int), other)
                if a ~= n then signal failure("wrong slot") end
            end check
        end number
        start_up = proc () returns (int)
            return (number$read(choose[number, 7](number$make(7),number$make(42))))
        end start_up
    "#;
    let build = |payload: &str| {
        fs::write(dir.join("choose.spc"), spec.replace("bad(int)", payload)).unwrap();
        fs::write(dir.join("main.clu"), main.replace("bad(int)", payload)).unwrap();
        common::try_build_in(
            dir,
            &["main.clu", "choose.spc"],
            &["--library".as_ref(), "choose.clu.o".as_ref()],
        )
    };
    let (built, exe) = build("bad(int)");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    assert_eq!(
        stdout_and_exit_code(Command::new(exe).output().unwrap()).1,
        Some(42)
    );
    let (failed, _) = build("bad(char)");
    assert!(!failed.status.success());
    let error = String::from_utf8_lossy(&failed.stderr);
    assert!(error.contains("CLU_v2_generic_choose"), "{error}");
}

#[test]
fn required_iterators_and_byte_comparisons_use_their_own_instances() {
    let program = r#"
        start_up = proc () returns (int)
            if pick() ~= 5 cor max[char]('z','a') ~= 'z' then return (1) end
            count: int := 0
            for ch: char in each[string]("ab") do count := count + 1 end
            return (count + 40)
        end start_up
    "#;
    let source = [
        include_str!("../../src/semantic/test_inputs/good/where_max.clu"),
        include_str!("../../src/semantic/test_inputs/good/where_iterator.clu"),
        program,
    ]
    .concat();
    assert_eq!(build_and_run(&source).1, Some(42));
}

#[test]
fn shared_type_equates_do_not_change_routine_identity_or_expand_into_symbol_names() {
    use std::fmt::Write;

    let mut src = String::from(
        "inner = struct[n: int]
        a = struct[x,y: inner]
        b = struct[x: struct[n: int],y: struct[n: int]]
        same = a$equal = b$equal
        t0 = record[a,b:int]\n",
    );
    for i in 1..=24 {
        writeln!(src, "t{i} = record[a,b:t{}]", i - 1).unwrap();
    }
    src.push_str(
        "start_up = proc () returns (int)
        get: proctype (t24) returns (t23) := t24$get_a
        it: itertype (array[t24]) yields (t24) := array[t24]$elements
        if same cand a$equal = b$equal then return (42) end
        return (1)
    end start_up",
    );
    assert_eq!(build_and_run(&src).1, Some(42));
}

#[test]
fn variant_copy_keeps_the_tag_that_selected_the_callback() {
    let program = r#"
        v = variant[active: hook, done: char]
        hook = cluster is make, copy, read
            rep = char
            make = proc (x: char) returns (cvt) return (x) end make
            read = proc (x: cvt) returns (char) return (x) end read
            copy = proc (x: cvt) returns (cvt)
                change: proctype (v,char) := v$change_done
                change(current(), 'x')
                return (x)
            end copy
        end hook
        current = proc () returns (v)
            own value: v := v$make_active(hook$make('\377'))
            return (value)
        end current
        start_up = proc () returns (int)
            result: v := v$copy(current())
            if ~v$is_done(current()) cor ~v$is_active(result) then return (1) end
            if hook$read(v$value_active(result)) ~= '\377' then return (2) end
            return (42)
        end start_up
    "#;
    assert_eq!(build_and_run(program).1, Some(42));
}

#[test]
fn two_parameterized_operations_can_share_the_same_requirements_at_every_level() {
    use std::fmt::Write;

    let mut src = String::from(
        "d0 = cluster is a, b
            rep = int
            a = proc [n:int] () end a
            b = proc [n:int] () end b
        end d0
        layer = cluster [t:type] is a, b
            rep = int
            a = proc [n:int] () where t has a[n], b[n]: proctype ()
                t$b[n]()
            end a
            b = proc [n:int] () where t has a[n], b[n]: proctype ()
                t$a[n]()
            end b
        end layer\nstart_up = proc () returns (int)\n",
    );
    for i in 1..=60 {
        writeln!(src, "d{i} = layer[d{}]", i - 1).unwrap();
    }
    src.push_str("d60$b[1]() return (42) end start_up");
    assert_eq!(build_and_run(&src).1, Some(42));
}
