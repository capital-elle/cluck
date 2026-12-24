//! Verify `emit_main_shim` produces valid LLVM IR for `start_up` entry points and rejects
//! signatures that cannot be called or returned from C's `main`.

use std::cell::RefCell;
use std::sync::Arc;

use inkwell::context::Context;

use super::{CodeGen, CodeGenContext, CodeGenError};
use crate::back_end::setup_target;
use crate::semantic::sem_tree::{self, TopLevelItem, TypeSpec};
use crate::testing::utils::{analyze_str, jit_engine, snapshot_codegen_context, string_bytes};

fn compile_with_shim<'ctx>(
    src: &str,
    codegen_ctx: &CodeGenContext<'ctx>,
) -> Result<sem_tree::Module, CodeGenError> {
    let (module, _) = analyze_str(src);
    let module = module.expect("source should analyze");
    module.codegen(codegen_ctx).expect("source should compile");
    let start_up = module
        .components
        .iter()
        .find_map(|item| match item {
            TopLevelItem::Procedure(proc) if proc.name == "start_up" => Some(proc),
            _ => None,
        })
        .expect("source should define start_up");
    codegen_ctx.emit_main_shim(start_up)?;
    Ok(module)
}

/// What the mock runtime saw while `main` ran.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct RuntimeCalls {
    init: u32,
    /// The status passed to each call of `CLU_RT_finish`.
    finish: Vec<i32>,
    /// The message passed to each call of `CLU_RT_uncaught_failure`.
    uncaught_failure: Vec<Vec<u8>>,
}

thread_local! {
    // Thread local because the tests run in parallel and JIT code runs on the calling thread.
    static CALLS: RefCell<RuntimeCalls> = RefCell::new(RuntimeCalls::default());
}

extern "C" fn mock_runtime_init() {
    CALLS.with_borrow_mut(|calls| calls.init += 1);
}

/// Mock `CLU_RT_finish`. It returns its status plus 1000, so a test can tell that `main` returned
/// what `CLU_RT_finish` did rather than start_up's status.
extern "C" fn mock_finish(status: i32) -> i32 {
    CALLS.with_borrow_mut(|calls| calls.finish.push(status));
    status.wrapping_add(1000)
}

extern "C" fn mock_uncaught_failure(message: *const std::ffi::c_void) -> i32 {
    // SAFETY: `main` passes the failure message, a string the JIT keeps alive.
    let message = unsafe { string_bytes(message as u64) }.to_vec();
    CALLS.with_borrow_mut(|calls| calls.uncaught_failure.push(message));
    77
}

/// Run the module's `main` in a JIT against a mock runtime, and return its exit code and the
/// runtime calls it made.
fn run_main_with_calls(codegen_ctx: &CodeGenContext) -> (i32, RuntimeCalls) {
    let engine = jit_engine(&codegen_ctx.module);
    let mocks = [
        ("CLU_RT_init_v1", mock_runtime_init as *const () as usize),
        ("CLU_RT_finish", mock_finish as *const () as usize),
        (
            "CLU_RT_uncaught_failure",
            mock_uncaught_failure as *const () as usize,
        ),
    ];
    for (name, address) in mocks {
        let function = codegen_ctx
            .module
            .get_function(name)
            .unwrap_or_else(|| panic!("main should declare {name}"));
        engine.add_global_mapping(&function, address);
    }
    CALLS.with_borrow_mut(|calls| *calls = RuntimeCalls::default());
    // SAFETY: `main` takes no arguments and returns C `int` (`i32`), and each runtime hook is
    // mapped to a function with its C type.
    let exit_code = unsafe {
        engine
            .get_function::<unsafe extern "C" fn() -> i32>("main")
            .expect("main should exist")
            .call()
    };
    let calls = CALLS.with_borrow(RuntimeCalls::clone);
    assert_eq!(calls.init, 1, "main should call CLU_RT_init_v1 once");
    (exit_code, calls)
}

/// Run `main` for a `start_up` that returns normally, and return the status it gave
/// `CLU_RT_finish`.
fn run_main(codegen_ctx: &CodeGenContext) -> i32 {
    let (exit_code, calls) = run_main_with_calls(codegen_ctx);
    assert!(calls.uncaught_failure.is_empty(), "{calls:?}");
    let [status] = calls.finish[..] else {
        panic!("main should call CLU_RT_finish once: {calls:?}");
    };
    assert_eq!(exit_code, status.wrapping_add(1000));
    status
}

#[test]
fn start_up_returning_int_emits_verified_i32_main() {
    let src = "start_up = proc () returns (int)\n  return (42)\nend start_up\n";
    let llvm_ctx = Context::create();
    let snapshot_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    compile_with_shim(src, &snapshot_ctx).expect("shim emission should succeed");
    snapshot_ctx
        .module
        .verify()
        .expect("module with main shim should verify");
    // The collector has to be running before start_up allocates anything.
    insta::assert_snapshot!(snapshot_ctx.get_ir(), @r###"
    ; ModuleID = 'clu_module'
    source_filename = "clu_module"
    target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
    target triple = "x86_64-unknown-linux-gnu"

    @"CLU_v1_proc_start_up$e90f8a0845e1bbf4.value" = constant { ptr, ptr } { ptr @"CLU_v1_proc_start_up$e90f8a0845e1bbf4.word", ptr null }
    @CLU_v1_def_start_up = constant i8 0

    define i32 @"CLU_v1_proc_start_up$e90f8a0845e1bbf4"(ptr %out) {
    entry:
      store i64 42, ptr %out, align 8
      ret i32 0
    }

    define private i32 @"CLU_v1_proc_start_up$e90f8a0845e1bbf4.word"(ptr %out, ptr %inst) {
    entry:
      %status = call i32 @"CLU_v1_proc_start_up$e90f8a0845e1bbf4"(ptr %out)
      ret i32 %status
    }

    declare void @CLU_RT_init_v1()

    declare i32 @CLU_RT_finish(i32)

    declare i32 @CLU_RT_uncaught_failure(ptr)

    declare void @CLU_RT_bad_status(i32)

    define i32 @main() {
    entry:
      %out = alloca [1 x i64], align 8
      call void @CLU_RT_init_v1()
      %status = call i32 @"CLU_v1_proc_start_up$e90f8a0845e1bbf4"(ptr %out)
      switch i32 %status, label %bad_status [
        i32 0, label %normal
        i32 1, label %failure
      ]

    normal:                                           ; preds = %entry
      %result = load i64, ptr %out, align 8
      %exit_status = trunc i64 %result to i32
      %exit = call i32 @CLU_RT_finish(i32 %exit_status)
      ret i32 %exit

    failure:                                          ; preds = %entry
      %message = load ptr, ptr %out, align 8
      %failed = call i32 @CLU_RT_uncaught_failure(ptr %message)
      ret i32 %failed

    bad_status:                                       ; preds = %entry
      call void @CLU_RT_bad_status(i32 %status)
      unreachable
    }
    "###);

    let jit_ctx = CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target());
    compile_with_shim(src, &jit_ctx).expect("shim emission should succeed");
    jit_ctx
        .module
        .verify()
        .expect("JIT module with main shim should verify");
    let exit_code = run_main(&jit_ctx);
    assert_eq!(exit_code, 42);
}

#[test]
fn start_up_truncates_int_results_outside_i32_range() {
    let cases = [
        ("0", 0_i32),
        ("1", 1_i32),
        ("-1", -1_i32),
        ("2147483647", i32::MAX),
        ("-2147483648", i32::MIN),
        ("4294967296", 0_i32),
        ("4294967338", 42_i32),
        ("-4294967254", 42_i32),
        ("9223372036854775807", i64::MAX as i32),
        ("-9223372036854775807 - 1", i64::MIN as i32),
    ];
    for (expr, expected) in cases {
        let src = format!("start_up = proc () returns (int)\n  return ({expr})\nend start_up\n");
        let llvm_ctx = Context::create();
        let codegen_ctx = CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target());
        compile_with_shim(&src, &codegen_ctx).expect("shim emission should succeed");
        codegen_ctx
            .module
            .verify()
            .expect("module with main shim should verify");
        let actual = run_main(&codegen_ctx);
        assert_eq!(actual, expected, "expr = {expr}");
    }
}

#[test]
fn start_up_without_results_emits_verified_i32_main_returning_zero() {
    let explicit_return = "start_up = proc ()\n  return\nend start_up\n";
    let falls_off_end = "start_up = proc ()\n  foo: int := 4\nend start_up\n";
    for src in [explicit_return, falls_off_end] {
        let llvm_ctx = Context::create();
        let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
        compile_with_shim(src, &codegen_ctx).expect("shim emission should succeed");
        codegen_ctx
            .module
            .verify()
            .expect("module with zero-exit main shim should verify");
        let ir = codegen_ctx.get_ir();
        assert!(ir.contains("call i32 @CLU_RT_finish(i32 0)"), "{ir}");

        let jit_ctx = CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target());
        compile_with_shim(src, &jit_ctx).expect("shim emission should succeed");
        jit_ctx
            .module
            .verify()
            .expect("JIT module with zero-exit main shim should verify");
        let exit_code = run_main(&jit_ctx);
        assert_eq!(exit_code, 0, "src = {src}");
    }
}

/// Run `main` for a `start_up` that signals failure, and return the message.
fn uncaught_failure_of(src: &str) -> Vec<u8> {
    let llvm_ctx = Context::create();
    let codegen_ctx = CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target());
    compile_with_shim(src, &codegen_ctx).expect("shim emission should succeed");
    codegen_ctx
        .module
        .verify()
        .expect("module with main shim should verify");
    let (exit_code, calls) = run_main_with_calls(&codegen_ctx);
    assert!(calls.finish.is_empty(), "{calls:?}");
    assert_eq!(
        exit_code, 77,
        "main should return what CLU_RT_uncaught_failure did"
    );
    let [message] = &calls.uncaught_failure[..] else {
        panic!("main should call CLU_RT_uncaught_failure once: {calls:?}");
    };
    message.clone()
}

#[test]
fn a_failure_from_start_up_is_reported_as_uncaught() {
    let falls_off_end = "start_up = proc () returns (int)\nend start_up\n";
    assert_eq!(uncaught_failure_of(falls_off_end), b"no return values");
}

#[test]
fn a_failure_passes_up_through_every_caller() {
    let src = "missing = proc () returns (int)\nend missing\n\
               middle = proc () returns (int)\n  return (missing() + 1)\nend middle\n\
               start_up = proc () returns (int)\n  middle()\n  return (0)\nend start_up\n";
    assert_eq!(uncaught_failure_of(src), b"no return values");
}

#[test]
fn start_up_rejects_non_int_return_types() {
    let cases = [
        ("real", "1.5", TypeSpec::Real),
        ("bool", "true", TypeSpec::Bool),
        ("char", "'a'", TypeSpec::Char),
        ("null", "nil", TypeSpec::Null),
        ("string", "\"hi\"", TypeSpec::String),
        (
            "array[int]",
            "array[int]$[1]",
            TypeSpec::Array(Arc::new(TypeSpec::Int)),
        ),
    ];
    for (clu_type, value, expected_type) in cases {
        let src =
            format!("start_up = proc () returns ({clu_type})\n  return ({value})\nend start_up\n");
        let llvm_ctx = Context::create();
        let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
        let err = compile_with_shim(&src, &codegen_ctx).unwrap_err();
        assert_eq!(err, CodeGenError::NonIntStartUpReturn(expected_type));
        assert!(codegen_ctx.module.get_function("main").is_none());
        codegen_ctx
            .module
            .verify()
            .expect("rejected start_up must not leave invalid IR");
    }
}

#[test]
fn start_up_rejects_record_and_struct_return_types() {
    use crate::semantic::sem_tree::{Field, Fields};

    let fields = || {
        Arc::new(
            Fields::new(vec![Field {
                name: "x".to_owned(),
                typ: TypeSpec::Int,
            }])
            .unwrap(),
        )
    };
    for (clu_type, expected_type) in [
        ("record[x: int]", TypeSpec::Record(fields())),
        ("struct[x: int]", TypeSpec::Struct(fields())),
    ] {
        let src = format!(
            "start_up = proc () returns ({clu_type})\n  v: {clu_type}\n  return (v)\nend start_up\n"
        );
        let llvm_ctx = Context::create();
        let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
        let err = compile_with_shim(&src, &codegen_ctx).unwrap_err();
        assert_eq!(err, CodeGenError::NonIntStartUpReturn(expected_type));
        assert!(codegen_ctx.module.get_function("main").is_none());
        codegen_ctx
            .module
            .verify()
            .expect("rejected start_up must not leave invalid IR");
    }
}

#[test]
fn start_up_rejects_a_generator() {
    let llvm_ctx = Context::create();
    let context = snapshot_codegen_context(&llvm_ctx, "clu_module");
    let err = compile_with_shim("start_up = proc [n:int] () end start_up", &context).unwrap_err();
    assert_eq!(err, CodeGenError::ParameterizedStartUp);
    assert!(context.module.get_function("main").is_none());
}

#[test]
fn start_up_rejects_parameters() {
    for (params, count) in [("x: int", 1), ("a, b: int", 2)] {
        let src = format!("start_up = proc ({params}) returns (int)\n  return (0)\nend start_up\n");
        let llvm_ctx = Context::create();
        let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
        let err = compile_with_shim(&src, &codegen_ctx).unwrap_err();
        assert_eq!(err, CodeGenError::StartUpTakesArguments(count));
        assert!(codegen_ctx.module.get_function("main").is_none());
        codegen_ctx
            .module
            .verify()
            .expect("rejected start_up must not leave invalid IR");
    }
}

#[test]
fn start_up_rejects_multiple_results() {
    let src = "start_up = proc () returns (int, int)\n  return (0, 1)\nend start_up\n";
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    let err = compile_with_shim(src, &codegen_ctx).unwrap_err();
    assert_eq!(err, CodeGenError::MultiResultStartUp(2));
    assert!(codegen_ctx.module.get_function("main").is_none());
}

#[test]
fn a_clu_proc_named_main_does_not_conflict_with_the_shim() {
    let src = "main = proc () returns (int)\n  return (1)\nend main\n\
               start_up = proc () returns (int)\n  return (main() + 1)\nend start_up\n";
    let llvm_ctx = Context::create();
    let codegen_ctx = CodeGenContext::new(&llvm_ctx, "clu_module", &setup_target());
    compile_with_shim(src, &codegen_ctx).expect("shim emission should succeed");
    codegen_ctx
        .module
        .verify()
        .expect("module with main shim should verify");
    assert_eq!(run_main(&codegen_ctx), 2);
}

#[test]
fn emitting_a_second_shim_is_an_error() {
    let src = "start_up = proc () returns (int)\n  return (0)\nend start_up\n";
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    let module = compile_with_shim(src, &codegen_ctx).expect("shim emission should succeed");
    let start_up = module
        .components
        .iter()
        .find_map(|item| match item {
            TopLevelItem::Procedure(proc) if proc.name == "start_up" => Some(proc),
            _ => None,
        })
        .expect("source should define start_up");

    let insert_block = codegen_ctx.builder.get_insert_block();
    assert_eq!(
        codegen_ctx.emit_main_shim(start_up).unwrap_err(),
        CodeGenError::SymbolAlreadyDefined("main".to_owned())
    );
    assert_eq!(codegen_ctx.builder.get_insert_block(), insert_block);
    codegen_ctx
        .module
        .verify()
        .expect("rejected second shim must leave valid IR");
}

#[test]
fn emit_main_shim_errors_when_startup_function_not_in_module() {
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    let proc = sem_tree::Procedure {
        parameters: Default::default(),
        name: "start_up".to_owned(),
        arg_list: vec![],
        returns: vec![TypeSpec::Int],
        signals: vec![],
        body: sem_tree::RoutineBody {
            own_vars: vec![],
            statements: vec![],
        },
    };
    let err = codegen_ctx.emit_main_shim(&proc).unwrap_err();
    assert_eq!(
        err,
        CodeGenError::SymbolNotFoundInScope("start_up".to_owned())
    );
}

#[test]
fn the_shim_checks_the_signature_start_up_was_emitted_with() {
    let src = "start_up = proc () returns (int, int)\n  return (0, 1)\nend start_up\n";
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    let (module, _) = analyze_str(src);
    let module = module.expect("source should analyze");
    module.codegen(&codegen_ctx).expect("source should compile");
    let mut start_up = module.components[0]
        .procedures()
        .next()
        .expect("start_up should be a procedure")
        .clone();
    start_up.returns = vec![TypeSpec::Int];
    assert_eq!(
        codegen_ctx.emit_main_shim(&start_up).unwrap_err(),
        CodeGenError::MultiResultStartUp(2)
    );
    assert!(codegen_ctx.module.get_function("main").is_none());
}

#[test]
fn main_buffer_covers_start_up_signal_values() {
    let src = "start_up = proc () signals (pair(int, int))\n  signal pair(1, 2)\nend start_up\n";
    let llvm_ctx = Context::create();
    let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
    compile_with_shim(src, &codegen_ctx).expect("shim emission should succeed");
    let ir = codegen_ctx.get_ir();
    // main's buffer is the only %out that is allocated rather than passed in.
    assert!(ir.contains("%out = alloca [2 x i64]"), "{ir}");
}

#[test]
fn a_declared_signal_from_start_up_is_reported_as_unhandled() {
    let cases = [
        ("true", b"unhandled exception: pair".as_slice()),
        ("false", b"unhandled exception: zero".as_slice()),
    ];
    for (flag, expected) in cases {
        let src = format!(
            "flag = proc () returns (bool)\n  return ({flag})\nend flag\n\
             start_up = proc () signals (zero, pair(int, int))\n  \
               if flag() then signal pair(1, 2) else signal zero end\n\
             end start_up\n"
        );
        assert_eq!(uncaught_failure_of(&src), expected, "flag = {flag}");
    }
}
