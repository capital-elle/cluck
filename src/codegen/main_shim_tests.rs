//! Verify `emit_main_shim` produces valid LLVM IR for `start_up` entry points and rejects
//! signatures that cannot be called or returned from C's `main`.

use std::cell::Cell;

use inkwell::context::Context;
use inkwell::OptimizationLevel;

use super::{CodeGen, CodeGenContext, CodeGenError};
use crate::back_end::setup_target;
use crate::semantic::sem_tree::{self, TopLevelItem, TypeSpec};
use crate::testing::utils::{analyze_str, snapshot_codegen_context};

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

thread_local! {
    // Thread local because the tests run in parallel and JIT code runs on the calling thread.
    static INIT_CALLS: Cell<u32> = const { Cell::new(0) };
}

extern "C" fn mock_runtime_init() {
    INIT_CALLS.set(INIT_CALLS.get() + 1);
}

/// Run the module's `main` in a JIT, with a mock `CLU_RT_init`, and return its exit code. Also
/// checks that `main` started the runtime exactly once.
fn run_main(codegen_ctx: &CodeGenContext) -> i32 {
    let engine = codegen_ctx
        .module
        .create_jit_execution_engine(OptimizationLevel::None)
        .expect("JIT should start");
    let init = codegen_ctx
        .module
        .get_function("CLU_RT_init")
        .expect("main should declare CLU_RT_init");
    engine.add_global_mapping(&init, mock_runtime_init as *const () as usize);
    INIT_CALLS.set(0);
    // SAFETY: `main` takes no arguments and returns C `int` (`i32`), and `CLU_RT_init` is mapped
    // to a function with its C type.
    let exit_code = unsafe {
        engine
            .get_function::<unsafe extern "C" fn() -> i32>("main")
            .expect("main should exist")
            .call()
    };
    assert_eq!(INIT_CALLS.get(), 1, "main should call CLU_RT_init once");
    exit_code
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
    let ir = snapshot_ctx.get_ir();
    assert!(ir.contains("define i32 @main()"), "{ir}");
    assert!(ir.contains("trunc i64"), "{ir}");
    // The collector has to be running before start_up allocates anything.
    let init = ir
        .find("call void @CLU_RT_init()")
        .expect("main should call CLU_RT_init");
    let start_up = ir
        .find("call i64 @CLU_proc_start_up()")
        .expect("main should call start_up");
    assert!(init < start_up, "{ir}");
    assert!(ir.contains("ret i32"), "{ir}");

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
        assert!(ir.contains("define i32 @main()"), "{ir}");
        assert!(ir.contains("ret i32 0"), "{ir}");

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
            TypeSpec::Array(Box::new(TypeSpec::Int)),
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
        name: "start_up".to_owned(),
        arg_list: vec![],
        returns: vec![TypeSpec::Int],
        body: sem_tree::RoutineBody { statements: vec![] },
    };
    let err = codegen_ctx.emit_main_shim(&proc).unwrap_err();
    assert_eq!(
        err,
        CodeGenError::SymbolNotFoundInScope("start_up".to_owned())
    );
}
