use crate::{build_and_run, common, stdout_and_exit_code};
use std::{fs, process::Command};

#[test]
fn force_gives_back_a_value_of_every_kind_of_type() {
    let result = build_and_run(
        "point = record[x, y: int]
         cell = cluster is make, get
             rep = char
             make = proc (c: char) returns (cvt) return (c) end make
             get = proc (c: cvt) returns (char) return (c) end get
         end cell

         show = proc (x: any)
             out: stream := stream$primary_output()
             stream$putl(out, \"int \" || int$unparse(force[int](x)))
                 except when wrong_type: end
             stream$putl(out, \"real \" || real$unparse(force[real](x)))
                 except when wrong_type: end
             if force[bool](x) then stream$putl(out, \"true\") end
                 except when wrong_type: end
             stream$putl(out, \"char \" || string$c2s(force[char](x)))
                 except when wrong_type: end
             stream$putl(out, \"string \" || force[string](x))
                 except when wrong_type: end
             if force[null](x) = nil then stream$putl(out, \"nil\") end
                 except when wrong_type: end
             stream$putl(out, \"array \" || int$unparse(force[array[int]](x)[1]))
                 except when wrong_type: end
             stream$putl(out, \"point \" || int$unparse(force[point](x).y))
                 except when wrong_type: end
             stream$putl(out, \"cell \" || string$c2s(cell$get(force[cell](x))))
                 except when wrong_type: end
             force[array[any]](x)
                 except when wrong_type: return end
             stream$putl(out, \"array[any]\")
         end show

         start_up = proc () returns (int)
             show(-7) show(2.5) show(true) show('c') show(\"s\") show(nil)
             show(array[int]$[8])
             show(point${x: 1, y: 2})
             show(cell$make('z'))
             show(array[any]$[8])
             return (0)
         end start_up",
    );
    let expected =
        "int -7\nreal 2.5\ntrue\nchar c\nstring s\nnil\narray 8\npoint 2\ncell z\narray[any]\n";
    assert_eq!(result, (expected.to_owned(), Some(0)));
}

#[test]
fn an_unhandled_wrong_type_stops_the_program() {
    let output = common::build_and_run(
        "start_up = proc () returns (int)
             x: any := 3
             return (string$size(force[string](x)))
         end start_up",
    );
    assert_eq!(output.stderr, b"failure: unhandled exception: wrong_type\n");
    assert_eq!(output.status.code(), Some(1));
}

// An any shares the object it was assigned, rather than holding a copy.
#[test]
fn an_update_through_a_forced_array_changes_the_original() {
    let result = build_and_run(
        "start_up = proc () returns (int)
             a: array[int] := array[int]$[1]
             x: any := a
             y: any := x
             force[array[int]](y)[1] := 5
             return (a[1])
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(5)));
}

// When t is any, the value is already a box. Boxing it again would lose its type.
#[test]
fn a_type_parameter_that_stands_for_any_is_not_boxed_again() {
    let result = build_and_run(
        "box_it = proc [t: type] (v: t) returns (any)
             return (v)
         end box_it
         to_any = proc [t: type] (x: any) returns (t) signals (wrong_type)
             return (force[t](x)) resignal wrong_type
         end to_any
         start_up = proc () returns (int)
             x: any := box_it[any](box_it[int](7))
             c: char := force[char](box_it[char]('c'))
             return (force[int](force[any](x)) + to_any[int](to_any[any](x)) + char$c2i(c))
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(7 + 7 + 99)));
}

// A cluster's type differs from its rep, even when the rep is any.
#[test]
fn a_cluster_value_is_boxed_with_the_clusters_type() {
    let result = build_and_run(
        "holder = cluster is make, add, get
             rep = any
             make = proc (n: int) returns (cvt) return (n) end make
             add = proc (h: any, n: int) returns (cvt)
                 return (force[int](down(force[holder](h))) + n)
             end add
             get = proc (h: cvt) returns (any) return (h) end get
         end holder
         cell = cluster [t: type] is make, get
             rep = t
             make = proc (x: t) returns (cvt) return (x) end make
             get = proc (c: cvt) returns (t) return (c) end get
         end cell
         start_up = proc () returns (int)
             x: any := holder$make(1) + 2
             force[int](x)
                 except when wrong_type: x := holder$get(force[holder](x)) end
             c: any := cell[char]$make('a')
             force[char](c)
                 except when wrong_type:
                     return (force[int](x) + char$c2i(cell[char]$get(force[cell[char]](c))))
                 end
             return (0)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(3 + 97)));
}

#[test]
fn results_items_and_fields_convert_to_the_types_of_their_variables() {
    let result = build_and_run(
        "pair = record[a: any, b: int]
         counter = cluster is next
             rep = null
             own n: int := 0
             next = proc () returns (int)
                 n := n + 1
                 return (n)
             end next
         end counter
         two = proc () returns (char, any)
             return ('x', 'y')
         end two
         items = iter () yields (char, int)
             yield ('p', 1)
             yield ('q', 2)
         end items
         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             x, y: any := two()
             stream$putl(out, string$append(string$c2s(force[char](x)), force[char](y)))
             for c: any, n: int in items() do
                 x := c
                 for y in int$from_to(n, n) do end
             end
             stream$putl(out, string$append(int$unparse(force[int](y)), force[char](x)))
             % A grouped value is evaluated once for each field (sec. 10.6.3).
             p: pair := pair${b, a: counter$next()}
             p.a := p.b * 10 + force[int](p.a)
             stream$putl(out, int$unparse(force[int](p.a)))
             return (0)
         end start_up",
    );
    assert_eq!(result, ("xy\n2q\n12\n".to_owned(), Some(0)));
}

#[test]
fn collections_of_any_keep_their_elements_alive() {
    let result = build_and_run(
        "start_up = proc () returns (int)
             own kept: any := string$concat(\"own\", \"ed\")
             a: array[any] := array[any]$[]
             for i: int in int$from_to(1, 20000) do
                 array[any]$addh(a, int$unparse(i))
             end
             s: sequence[any] := sequence[any]$a2s(a)
             o: oneof[x: any] := oneof[x: any]$make_x(s[2])
             total: int := string$size(force[string](kept))
             for i: int in int$from_to(1, 20000) do
                 if int$parse(force[string](s[i])) ~= i then return (1) end
                 end
             tagcase o tag x (v: any): total := total + int$parse(force[string](v)) end
             return (total)
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(5 + 2)));
}

#[test]
fn constants_can_hold_values_of_any_type() {
    let result = build_and_run(
        "mixed = sequence[any]$[3, \"four\", force[int]]
         last = mixed[2]
         get = force[int]
         getter = proctype (any) returns (int) signals (wrong_type)
         start_up = proc () returns (int)
             same: getter := force[getter](mixed[3])
             return (get(mixed[1]) + string$size(force[string](last)) + same(5))
         end start_up",
    );
    assert_eq!(result, (String::new(), Some(3 + 4 + 5)));
}

// Both files need the same descriptor for each type and the same record for force[int].
#[test]
fn types_and_force_values_match_across_files() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    let files = [
        (
            "label.clu",
            "label = cluster is make, get
                 rep = int
                 make = proc (n: int) returns (cvt) return (n) end make
                 get = proc (t: cvt) returns (int) return (t) end get
             end label",
        ),
        (
            "boxes.clu",
            "box_label = proc (n: int) returns (any)
                 return (label$make(n))
             end box_label
             box_list = proc () returns (any)
                 return (array[record[t: label]]$[record[t: label]${t: label$make(4)}])
             end box_list
             get_force = proc [t: type] () returns (proctype (any) returns (t) signals (wrong_type))
                 return (force[t])
             end get_force",
        ),
        (
            "main.clu",
            "start_up = proc () returns (int)
                 f: proctype (any) returns (int) signals (wrong_type) := get_force[int]()
                 if f ~= force[int] cor get_force[label]() ~= force[label] then return (1) end
                 n: int := f(30) + label$get(force[label](box_label(2)))
                 return (n + label$get(force[array[record[t: label]]](box_list())[1].t))
             end start_up",
        ),
    ];
    for (name, source) in files {
        fs::write(dir.join(name), source).unwrap();
    }
    let program = common::build_in(dir, &["main.clu", "boxes.clu", "label.clu"], &[]);
    let result = stdout_and_exit_code(Command::new(program).output().unwrap());
    assert_eq!(result, (String::new(), Some(36)));
}
