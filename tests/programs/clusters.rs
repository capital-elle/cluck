//! Clusters and calls to their operations.

use std::fs;
use std::process::Command;

use super::stdout_and_exit_code;
use crate::common;

#[test]
fn a_program_calls_the_operations_of_a_cluster_in_another_file() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()
             stream$putl(out, int$unparse(counter$double(21)))
             n: int := 0
             n := counter$double(-1)
                 except when negative: n := 7
                 end
             stream$putl(out, int$unparse(n))
             return (0)
         end start_up\n",
    )
    .unwrap();
    fs::write(
        dir.join("counter.clu"),
        "counter = cluster is double
             rep = int
             double = proc (n: int) returns (int) signals (negative)
                 if n < 0 then
                     signal negative
                 end
                 return (add(n, n))
             end double
             add = proc (a, b: int) returns (int)
                 return (a + b)
             end add
         end counter\n",
    )
    .unwrap();
    // main.clu comes first, so its call names a cluster from a file that is added later.
    let output = Command::new(common::build_in(dir, &["main.clu", "counter.clu"], &[]))
        .output()
        .expect("compiled program should execute");
    let (stdout, code) = stdout_and_exit_code(output);
    assert_eq!(stdout, "42\n7\n");
    assert_eq!(code, Some(0));
}

#[test]
fn cvt_values_keep_their_rep_across_the_cluster_boundary() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "point = cluster is create, shift, get_x, same_x
             rep = record[x, y: int]
             create = proc (x, y: int) returns (cvt)
                 return (rep${x: x, y: y})
             end create
             shift = proc (p: cvt, dx: int) returns (cvt)
                 return (rep${x: p.x + dx, y: p.y})
             end shift
             get_x = proc (p: cvt) returns (int)
                 return (p.x)
             end get_x
             same_x = proc (a, b: cvt) returns (bool)
                 return (a.x = b.x)
             end same_x
         end point

         meters = cluster is create, value
             rep = real
             create = proc (r: real) returns (cvt) signals (negative(cvt))
                 if r < 0.0 then
                     signal negative(r)
                 end
                 return (r)
             end create
             value = proc (m: cvt) returns (real)
                 return (m)
             end value
         end meters

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             p: point := point$shift(point$create(3, 4), 2)
             stream$putl(out, int$unparse(point$get_x(p)))
             if point$same_x(p, point$create(5, 0)) then
                 stream$putl(out, \"same\")
             end
             m: meters := meters$create(-1.5)
                 except when negative (bad: meters): m := bad
                 end
             stream$putl(out, real$unparse(meters$value(m)))
             return (0)
         end start_up\n",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu"], &[]))
        .output()
        .expect("compiled program should execute");
    let (stdout, code) = stdout_and_exit_code(output);
    assert_eq!(stdout, "5\nsame\n-1.5\n");
    assert_eq!(code, Some(0));
}

#[test]
fn up_and_down_view_one_object_as_the_rep_or_the_cluster() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("main.clu"),
        "point = cluster is create, get_x, set_x
             rep = record[x, y: int]
             create = proc (x, y: int) returns (point)
                 return (up(rep${x: x, y: y}))
             end create
             get_x = proc (p: point) returns (int)
                 return (down(p).x)
             end get_x
             set_x = proc (p: point, x: int)
                 down(p).x := x
             end set_x
         end point

         meters = cluster is create, value
             rep = real
             create = proc (r: real) returns (meters)
                 return (up(r))
             end create
             value = proc (m: meters) returns (real)
                 return (down(m))
             end value
         end meters

         distance = cluster is create, value
             rep = meters
             create = proc (r: real) returns (distance)
                 return (up(meters$create(r)))
             end create
             value = proc (d: distance) returns (real)
                 return (meters$value(down(d)))
             end value
         end distance

         start_up = proc () returns (int)
             out: stream := stream$primary_output()
             p: point := point$create(1, 2)
             point$set_x(p, 7)
             stream$putl(out, int$unparse(point$get_x(p)))
             stream$putl(out, real$unparse(meters$value(meters$create(-2.5))))
             stream$putl(out, real$unparse(distance$value(distance$create(1.25))))
             return (0)
         end start_up\n",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu"], &[]))
        .output()
        .expect("compiled program should execute");
    let (stdout, code) = stdout_and_exit_code(output);
    assert_eq!(stdout, "7\n-2.5\n1.25\n");
    assert_eq!(code, Some(0));
}

#[test]
fn operator_index_and_component_syntax_call_the_clusters_operations() {
    let directory = tempfile::tempdir().unwrap();
    let dir = directory.path();
    fs::write(
        dir.join("gaussian.clu"),
        "gaussian = cluster is create, add, minus, equal, get_re, set_re, fetch, store
             rep = record[re, im: int]
             create = proc (re, im: int) returns (cvt)
                 return (rep${re: re, im: im})
             end create
             add = proc (a, b: cvt) returns (cvt)
                 return (rep${re: a.re + b.re, im: a.im + b.im})
             end add
             minus = proc (a: cvt) returns (cvt)
                 return (rep${re: -a.re, im: -a.im})
             end minus
             equal = proc (a, b: cvt) returns (bool)
                 return (a.re = b.re cand a.im = b.im)
             end equal
             get_re = proc (a: cvt) returns (int)
                 return (a.re)
             end get_re
             set_re = proc (a: cvt, re: int)
                 a.re := re
             end set_re
             fetch = proc (a: cvt, i: int) returns (int) signals (bounds)
                 if i = 1 then
                     return (a.re)
                 elseif i = 2 then
                     return (a.im)
                 end
                 signal bounds
             end fetch
             store = proc (a: cvt, i: int, x: int)
                 if i = 1 then
                     a.re := x
                 else
                     a.im := x
                 end
             end store
         end gaussian\n",
    )
    .unwrap();
    // The cluster is in another file, so its operations are external to main.clu.
    fs::write(
        dir.join("main.clu"),
        "start_up = proc () returns (int)
             out: stream := stream$primary_output()
             a: gaussian := gaussian$create(1, 2)
             b: gaussian := a + gaussian$create(10, 20)
             stream$putl(out, int$unparse(b.re) || \" \" || int$unparse(b[2]))
             c: gaussian := -b
             stream$putl(out, int$unparse(c.re))
             if a = gaussian$create(1, 2) cand a ~= b then
                 stream$putl(out, \"equal\")
             end
             a.re := 5
             a[2] := 6
             stream$putl(out, int$unparse(a[1]) || \" \" || int$unparse(a[2]))
             n: int := a[3]
                 except when bounds: n := -1
                 end
             stream$putl(out, int$unparse(n))
             return (0)
         end start_up\n",
    )
    .unwrap();
    let output = Command::new(common::build_in(dir, &["main.clu", "gaussian.clu"], &[]))
        .output()
        .expect("compiled program should execute");
    let (stdout, code) = stdout_and_exit_code(output);
    assert_eq!(stdout, "11 22\n-11\nequal\n5 6\n-1\n");
    assert_eq!(code, Some(0));
}
