//! How `start_up` becomes the program's exit status, and calls back to it.

use super::build_and_run_exit_code;

#[test]
fn compiled_startup_returning_42_builds_and_exits_with_42() {
    let code = build_and_run_exit_code(
        "start_up = proc () returns (int)\n    return (42)\nend start_up\n",
    );
    assert_eq!(code, Some(42));
}

#[test]
fn compiled_startup_without_results_builds_and_exits_with_0() {
    let code = build_and_run_exit_code("start_up = proc ()\n    return\nend start_up\n");
    assert_eq!(code, Some(0));
}

#[test]
fn compiled_startup_without_results_or_return_exits_with_0() {
    let code = build_and_run_exit_code("start_up = proc()\n  foo: int := 4\nend start_up\n");
    assert_eq!(code, Some(0));
}

#[test]
fn compiled_empty_startup_exits_with_0() {
    let code = build_and_run_exit_code("start_up = proc()\nend start_up\n");
    assert_eq!(code, Some(0));
}

#[test]
fn compiled_call_to_empty_procedure_returns_to_caller() {
    let code = build_and_run_exit_code(
        "f = proc()\nend f\n\nstart_up = proc() returns (int)\n  f()\n  return (37)\nend start_up\n",
    );
    assert_eq!(code, Some(37));
}

#[test]
fn a_proc_named_after_a_c_library_function_does_not_replace_it() {
    // `**` on reals calls the C library's pow, which a CLU proc named pow must not replace.
    let code = build_and_run_exit_code(
        "pow = proc (x, y: real) returns (real)\n    return (0.0)\nend pow\n\n\
         start_up = proc () returns (int)\n\
             if pow(2.0, 3.0) ~= 0.0 then return (1) end\n\
             if 2.0 ** 3.0 ~= 8.0 then return (2) end\n\
             return (0)\n\
         end start_up\n",
    );
    assert_eq!(code, Some(0));
}
