//! Verify `except` / `when` handler codegen: handler dispatch, nested frame popping,
//! implicit handlers, name lists, post-`except` continuation and scope, loops, and helpers.

use inkwell::context::Context;

use super::{proc_symbol, CodeGen, CodeGenError};
use crate::semantic::sem_tree::{
    Body, Expression, HandlerArgs, OthersHandler, Primary, Statement, TopLevelItem, TypeSpec,
    TypedExpression, WhenHandler,
};
use crate::testing::utils::{
    analyze_str, proc1, snapshot_codegen_context, string_bytes, with_jit, TEST_SLOTS,
};

#[test]
fn nested_except_pops_frame_before_handler_body() {
    let src = "\
raise_int = proc (n: int) returns (int) signals (e(int))
    if n < 0 then
        signal e(n)
    end
    return (n)
end raise_int

raise_str = proc () returns (int) signals (e(string))
    signal e(\"from inner\")
end raise_str

run = proc (n: int) returns (int, string)
    out_i: int := 0
    out_s: string := \"ok\"
    begin
        out_i := raise_int(n)
            except when e (x: int):
                out_i := x
                if x < -1 then
                    out_i := raise_str()
                end
            end
    end
        except when e (s: string):
            out_s := s
        end
    return (out_i, out_s)
end run";

    with_jit(src, |engine| {
        // SAFETY: `run` takes one `int` (`i64`) and writes `(int, string)` into `slots`.
        let run = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64, i64) -> u32>(&proc_symbol("run"))
                .expect("run should exist")
        };

        let mut slots = [0_u64; TEST_SLOTS];
        // Normal path.
        assert_eq!(unsafe { run.call(slots.as_mut_ptr(), 5) }, 0);
        assert_eq!(slots[0] as i64, 5);
        assert_eq!(unsafe { string_bytes(slots[1]) }, b"ok");

        // `S` raises `e(int)` -> inner handler runs and finishes normally.
        assert_eq!(unsafe { run.call(slots.as_mut_ptr(), -1) }, 0);
        assert_eq!(slots[0] as i64, -1);
        assert_eq!(unsafe { string_bytes(slots[1]) }, b"ok");

        // Inner handler raises `e(string)` -> inner frame is already popped, so outer catches it.
        assert_eq!(unsafe { run.call(slots.as_mut_ptr(), -2) }, 0);
        assert_eq!(slots[0] as i64, -2);
        assert_eq!(unsafe { string_bytes(slots[1]) }, b"from inner");
    });
}

#[test]
fn unhandled_signal_reaches_implicit_handler_and_failure_handler_catches_failure() {
    let src = "\
callee = proc (mode: int) returns (string) signals (e, other)
    if mode = 0 then
        signal e
    elseif mode = 1 then
        signal failure(\"boom\")
    elseif mode = 2 then
        signal other
    end
    return (\"fine\")
end callee

only_other = proc (mode: int) returns (string)
    s: string := callee(mode)
        except when other:
            s := \"caught other\"
        end
    return (s)
end only_other

catch_failure = proc (mode: int) returns (string)
    s: string := callee(mode)
        except when failure (msg: string):
            s := msg
        end
    return (s)
end catch_failure";

    with_jit(src, |engine| {
        // SAFETY: both procs take `(ptr, i64) -> u32` and write at most 1 slot.
        unsafe {
            let only_other = engine
                .get_function::<unsafe extern "C" fn(*mut u64, i64) -> u32>(&proc_symbol(
                    "only_other",
                ))
                .expect("only_other should exist");
            let catch_failure = engine
                .get_function::<unsafe extern "C" fn(*mut u64, i64) -> u32>(&proc_symbol(
                    "catch_failure",
                ))
                .expect("catch_failure should exist");

            let mut slots = [0_u64; TEST_SLOTS];
            assert_eq!(only_other.call(slots.as_mut_ptr(), 0), 1);
            assert_eq!(string_bytes(slots[0]), b"unhandled exception: e");

            assert_eq!(only_other.call(slots.as_mut_ptr(), 2), 0);
            assert_eq!(string_bytes(slots[0]), b"caught other");

            assert_eq!(catch_failure.call(slots.as_mut_ptr(), 1), 0);
            assert_eq!(string_bytes(slots[0]), b"boom");

            assert_eq!(catch_failure.call(slots.as_mut_ptr(), 3), 0);
            assert_eq!(string_bytes(slots[0]), b"fine");
        }
    });
}

#[test]
fn when_name_list_receives_value_for_each_named_signal() {
    let src = "\
choose = proc (which: int) returns (int) signals (a(int), b(int))
    if which = 0 then
        signal a(11)
    elseif which = 1 then
        signal b(22)
    end
    return (33)
end choose

handle_both = proc (which: int) returns (int)
    return (choose(which))
        except when a, b (x: int):
            return (x + 100)
        end
end handle_both";

    with_jit(src, |engine| {
        // SAFETY: `handle_both` takes one `int` and returns one `int`.
        let handle_both = unsafe { proc1::<i64>(engine, "handle_both") };
        assert_eq!(handle_both(0) as i64, 111);
        assert_eq!(handle_both(1) as i64, 122);
        assert_eq!(handle_both(2) as i64, 33);
    });
}

#[test]
fn when_handler_receives_every_value_of_a_multi_value_signal() {
    let src = "\
raise3 = proc (flag: bool) signals (e(bool, int, string))
    signal e(flag, -7, \"hi\")
end raise3

catch3 = proc (flag: bool) returns (bool, int, string)
    raise3(flag)
        except when e (b: bool, n: int, s: string):
            return (b, n, s)
        end
    return (false, 0, \"none\")
end catch3";

    with_jit(src, |engine| {
        // SAFETY: `catch3` takes one `bool` (`i1`) after `%out` and writes 3 slots.
        let catch3 = unsafe {
            engine
                .get_function::<unsafe extern "C" fn(*mut u64, bool) -> u32>(&proc_symbol("catch3"))
                .expect("catch3 should exist")
        };
        for flag in [true, false] {
            let mut slots = [u64::MAX; TEST_SLOTS];
            // SAFETY: `slots` has `TEST_SLOTS` 8-byte slots, sufficient for `catch3`.
            let status = unsafe { catch3.call(slots.as_mut_ptr(), flag) };
            assert_eq!(status, 0);
            assert_eq!(slots[0] & 0xff, u64::from(flag), "flag = {flag}");
            assert_eq!(slots[1] as i64, -7);
            // SAFETY: the JIT is alive and slot 2 holds the caught string.
            assert_eq!(unsafe { string_bytes(slots[2]) }, b"hi");
        }
    });
}

#[test]
fn execution_and_attached_declarations_continue_after_except() {
    let src = "\
signaller = proc (i: int) returns (int) signals (zero, negative(int))
    if i < 0 then
        signal negative(-i)
    elseif i > 0 then
        return (i)
    else
        signal zero
    end
end signaller

after_except = proc (i: int) returns (int)
    x: int := signaller(i)
        except
            when negative (m: int):
                x := m
            when zero:
                x := 0
        end
    x := x + 10
    return (x)
end after_except";

    with_jit(src, |engine| {
        // SAFETY: `after_except` takes one `int` and returns one `int`.
        let after_except = unsafe { proc1::<i64>(engine, "after_except") };
        assert_eq!(after_except(7) as i64, 17);
        assert_eq!(after_except(-5) as i64, 15);
        assert_eq!(after_except(0) as i64, 10);
    });
}

#[test]
fn except_inside_while_loop_supports_break_and_continue() {
    let src = "\
step = proc (i: int) returns (int) signals (skip, stop)
    if i = 2 cor i = 4 then
        signal skip
    elseif i = 6 then
        signal stop
    end
    return (i)
end step

sum_until_stop = proc (limit: int) returns (int)
    i: int := 0
    total: int := 0
    while i < limit do
        i := i + 1
        total := total + step(i)
            except
                when skip:
                    continue
                when stop:
                    break
            end
        total := total + 100
    end
    return (total)
end sum_until_stop";

    with_jit(src, |engine| {
        // SAFETY: `sum_until_stop` takes one `int` and returns one `int`.
        let sum_until_stop = unsafe { proc1::<i64>(engine, "sum_until_stop") };
        // i=1: +1 +100 = 101; i=2: skip; i=3: +3 +100 = 204; i=4: skip; i=5: +5 +100 = 309; i=6: stop.
        assert_eq!(sum_until_stop(10) as i64, 309);
        // If limit=3, loop finishes normally: i=1 (+101), i=2 (skip), i=3 (+103) = 204.
        assert_eq!(sum_until_stop(3) as i64, 204);
    });
}

#[test]
fn record_helper_first_used_inside_except_verifies_without_borrowing_caller_handlers() {
    let src = "\
pair = record[a: int, b: record[n: int]]

copy_and_compare = proc (p: pair) returns (bool)
    ok: bool := false
    begin
        q: pair := pair$copy(p)
        ok := pair$similar(p, q)
    end
        except when failure (msg: string):
            ok := false
        end
    return (ok)
end copy_and_compare";

    let (module, _) = analyze_str(src);
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    module
        .expect("source should analyze")
        .codegen(&codegen_ctx)
        .expect("source should compile");
    codegen_ctx
        .module
        .verify()
        .expect("module with helper emitted inside except should verify");
}

#[test]
fn buffer_sizer_visits_handler_bodies_even_when_attached_statement_terminates() {
    let src = "\
signaller = proc (i: int) returns (int) signals (neg(int))
    if i < 0 then
        signal neg(-i)
    end
    return (i)
end signaller

two_vals = proc (n: int) returns (int, int)
    return (n, n + 1)
end two_vals

run = proc (i: int) returns (int)
    return (signaller(i))
        except when neg (m: int):
            a: int, b: int := two_vals(m)
            return (a + b)
        end
end run";

    with_jit(src, |engine| {
        // SAFETY: `run` takes one `int` and returns one `int`.
        let run = unsafe { proc1::<i64>(engine, "run") };
        assert_eq!(run(4) as i64, 4);
        assert_eq!(run(-5) as i64, 11);
    });
}

#[test]
fn mismatched_handler_var_types_are_rejected_at_call_site() {
    let src = "\
signaller = proc () signals (e(int))
    signal e(1)
end signaller

caller = proc ()
    signaller()
        except when e (x: int):
        end
end caller";

    let (module, _) = analyze_str(src);
    let mut module = module.expect("source should analyze");
    let TopLevelItem::Procedure(caller) = &mut module.components[1] else {
        panic!("the second item should be a procedure");
    };
    let Statement::Except { handlers, .. } = &mut caller.body.statements[0] else {
        panic!("caller should contain an except statement");
    };
    let HandlerArgs::Vars(vars) = &mut handlers[0].args else {
        panic!("expected Vars handler");
    };
    vars[0].1 = TypeSpec::String;

    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    assert_eq!(
        module.codegen(&codegen_ctx).unwrap_err(),
        CodeGenError::BuildFailed(
            "when handler for 'e' vars don't match exception types".to_owned()
        )
    );
}

#[test]
fn failed_except_restores_handler_stack_and_scopes() {
    let llvm = Context::create();
    let context = snapshot_codegen_context(&llvm, "test");
    let function = context
        .module
        .add_function("f", llvm.i64_type().fn_type(&[], false), None);
    context
        .builder
        .position_at_end(llvm.append_basic_block(function, "entry"));

    let assign_missing = Statement::Assign {
        name: "missing".to_owned(),
        exp: TypedExpression {
            typ: TypeSpec::Int,
            exp: Expression::Primary(Primary::IntLiteral(1)),
        },
    };
    let failing_stmt = Statement::Except {
        statement: Box::new(assign_missing.clone()),
        handlers: vec![WhenHandler {
            names: vec!["e".to_owned()],
            args: HandlerArgs::Vars(vec![("hv".to_owned(), TypeSpec::Int)]),
            body: Body { statements: vec![] },
        }],
        others: None,
    };
    assert_eq!(
        failing_stmt.codegen(&context).unwrap_err(),
        CodeGenError::SymbolNotFoundInScope("missing".to_owned())
    );
    assert!(context.function.borrow().handlers.is_empty());
    assert_eq!(context.function.borrow().scopes.len(), 1);
    assert!(context.get_symbol("hv").is_none());

    let failing_handler = Statement::Except {
        statement: Box::new(Statement::Decl {
            vars: vec!["ok".to_owned()],
            typ: TypeSpec::Int,
        }),
        handlers: vec![WhenHandler {
            names: vec!["e".to_owned()],
            args: HandlerArgs::Vars(vec![("hv".to_owned(), TypeSpec::Int)]),
            body: Body {
                statements: vec![assign_missing.clone()],
            },
        }],
        others: None,
    };
    assert_eq!(
        failing_handler.codegen(&context).unwrap_err(),
        CodeGenError::SymbolNotFoundInScope("missing".to_owned())
    );
    assert!(context.function.borrow().handlers.is_empty());
    assert_eq!(context.function.borrow().scopes.len(), 1);
    assert!(context.get_symbol("hv").is_none());

    let failing_others = Statement::Except {
        statement: Box::new(Statement::Decl {
            vars: vec!["ok2".to_owned()],
            typ: TypeSpec::Int,
        }),
        handlers: vec![],
        others: Some(OthersHandler {
            var: Some("ov".to_owned()),
            body: Body {
                statements: vec![assign_missing.clone()],
            },
        }),
    };
    assert_eq!(
        failing_others.codegen(&context).unwrap_err(),
        CodeGenError::SymbolNotFoundInScope("missing".to_owned())
    );
    assert!(context.function.borrow().handlers.is_empty());
    assert_eq!(context.function.borrow().scopes.len(), 1);
    assert!(context.get_symbol("ov").is_none());
}

#[test]
fn bare_others_catches_declared_signals_and_failure() {
    let src = "\
callee = proc (mode: int) returns (int) signals (e(int))
    if mode = 0 then
        signal e(9)
    elseif mode = 1 then
        signal failure(\"boom\")
    end
    return (mode)
end callee

catch_any = proc (mode: int) returns (int)
    n: int := callee(mode)
        except
            others:
                n := -1
        end
    return (n)
end catch_any";

    with_jit(src, |engine| {
        // SAFETY: `catch_any` takes one `int` and returns one `int`.
        let catch_any = unsafe { proc1::<i64>(engine, "catch_any") };
        assert_eq!(catch_any(0) as i64, -1);
        assert_eq!(catch_any(1) as i64, -1);
        assert_eq!(catch_any(5) as i64, 5);
    });
}
