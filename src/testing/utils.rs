//! Provide helpers for parsing, semantic analysis, code generation, fixtures, and snapshot
//! assertions in tests.

use std::panic::{self, AssertUnwindSafe};
use std::path::Path;

use inkwell::OptimizationLevel;
use inkwell::context::Context;
use inkwell::execution_engine::ExecutionEngine;
use inkwell::module::Module;
use inkwell::targets::{TargetData, TargetTriple};

use crate::codegen::{CodeGenContext, proc_symbol};
use crate::lex::{SourceSpan, SpannedToken, TokenStream, token::lex_src};
use crate::parser::{self, ParseError, ast};
use crate::semantic::{
    analyzer::Analyzer,
    error::SemanticError,
    library::{Library, LibraryError},
    sem_tree,
};

/// Lex `source` into a token stream with byte-range spans attached to every token.
pub fn spanned_stream(source: &str) -> TokenStream {
    let tokens = lex_src(source)
        .spanned()
        .map(|(token, range)| SpannedToken {
            token: token.expect("source should lex"),
            span: SourceSpan::from_byte_range(source, range),
        })
        .collect();
    TokenStream::from_spanned(tokens)
}

/// Parse a source string into a module AST, returning the result or parse error.
pub fn try_parse_str(src: &str) -> Result<ast::Module, Vec<ParseError>> {
    let tokens = crate::lex::token::lex_src_or_die(src);
    parser::parse_module(&mut crate::lex::TokenStream::new(tokens))
}

/// Parse the source of an equate file, returning its equates or the parse error.
pub fn try_parse_equate_file_str(src: &str) -> Result<Vec<ast::SpannedEquate>, Vec<ParseError>> {
    let tokens = crate::lex::token::lex_src_or_die(src);
    parser::parse_equate_file(&mut crate::lex::TokenStream::new(tokens))
}

/// Parse a source string with each token's span, as the compiler does, so an error says where it
/// is. This costs more than [`try_parse_str`] for large sources.
pub fn try_parse_located_str(src: &str) -> Result<ast::Module, Vec<ParseError>> {
    parser::parse_module(&mut spanned_stream(src))
}

/// Parse an equate file with each token's span, like [`try_parse_located_str`].
pub fn try_parse_located_equate_file_str(
    src: &str,
) -> Result<Vec<ast::SpannedEquate>, Vec<ParseError>> {
    parser::parse_equate_file(&mut spanned_stream(src))
}

/// Parse a source string into a module AST, panicking on parse error.
pub fn parse_str(src: &str) -> ast::Module {
    try_parse_str(src).expect("test source should parse")
}

/// Parse an equate file and add its equates to the library.
pub fn register_equate_file_str(library: &mut Library, src: &str) -> Result<(), LibraryError> {
    let equates = try_parse_equate_file_str(src).expect("test equate file should parse");
    library.process_equate_file(&equates)
}

/// Parse and register a module's procedures in the library.
pub fn register_str(
    library: &mut Library,
    module_name: &str,
    src: &str,
) -> Result<ast::Module, LibraryError> {
    let ast = parse_str(src);
    library.process_module(module_name, &ast)?;
    Ok(ast)
}

/// Parse, register, and analyze a module using the given library. Registering a module runs
/// some semantic checks, such as resolving its signatures, so their errors are returned like
/// analysis errors.
pub fn analyze_with_library(
    src: &str,
    module_name: &str,
    library: &mut Library,
) -> Result<sem_tree::Module, SemanticError> {
    analyze_ast(&parse_str(src), module_name, library)
}

/// Like [`analyze_str`], parsing with spans so an error says where it is.
pub fn analyze_located_str(src: &str) -> Result<sem_tree::Module, SemanticError> {
    let ast = try_parse_located_str(src).expect("test source should parse");
    analyze_ast(&ast, "test_module", &mut Library::new())
}

fn analyze_ast(
    ast: &ast::Module,
    module_name: &str,
    library: &mut Library,
) -> Result<sem_tree::Module, SemanticError> {
    match library.process_module(module_name, ast) {
        Ok(()) => {}
        Err(LibraryError::Semantic(error)) => return Err(error),
        Err(error) => panic!("test source should register in the library: {error:?}"),
    }
    Analyzer::new(module_name, library).analyze(ast)
}

/// Parse and analyze a module with a fresh library, returning the result and library.
pub fn analyze_str(src: &str) -> (Result<sem_tree::Module, SemanticError>, Library) {
    let mut library = Library::new();
    let result = analyze_with_library(src, "test_module", &mut library);
    (result, library)
}

/// Read a test fixture file located relative to the current test module.
pub fn read_sibling_fixture(current_file: &str, relative: impl AsRef<Path>) -> String {
    let current_file = Path::new(env!("CARGO_MANIFEST_DIR")).join(current_file);
    let path = current_file
        .parent()
        .expect("test module should have a parent directory")
        .join(relative);
    std::fs::read_to_string(path).expect("test fixture should be readable")
}

/// Run `check` on every `.clu` fixture in `dir`, which is relative to the directory of
/// `current_file` (pass `file!()`). Each fixture's snapshot is named after its file, and every
/// fixture runs even if an earlier one fails.
///
/// This replaces `insta::glob!`, which keeps its failure count in process-wide state: while a glob
/// test runs, a failing snapshot in any other test thread is counted against the glob, and the
/// test that really failed passes.
pub fn for_each_fixture(current_file: &str, dir: &str, check: impl Fn(&Path)) {
    for_each_fixture_with_extension(current_file, dir, "clu", check)
}

/// Like [`for_each_fixture`], for fixtures with the given extension, such as `equ`.
pub fn for_each_fixture_with_extension(
    current_file: &str,
    dir: &str,
    extension: &str,
    check: impl Fn(&Path),
) {
    assert!(
        std::env::var_os("INSTA_GLOB_FILTER").is_none(),
        "INSTA_GLOB_FILTER is not supported, because fixture tests don't use insta::glob!. \
         Unset it, and name a test to run with `cargo test <name>` instead."
    );
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(current_file)
        .parent()
        .expect("test module should have a parent directory")
        .join(dir);
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .expect("fixture directory should be readable")
        .map(|entry| entry.expect("fixture entry should be readable").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no fixtures in {}", dir.display());

    let mut failed = vec![];
    for path in &paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("fixture names should be UTF-8");
        let mut settings = insta::Settings::clone_current();
        settings.set_input_file(path);
        settings.set_snapshot_suffix(name);
        let result = settings.bind(|| panic::catch_unwind(AssertUnwindSafe(|| check(path))));
        if result.is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "fixtures failed: {failed:?}");
}

/// The message a user would see for `error`, ending in a newline so a YAML snapshot writes it as a
/// block of plain text instead of a quoted string.
pub fn diagnostic(error: impl std::fmt::Display) -> String {
    format!("{error}\n")
}

#[macro_export]
macro_rules! assert_pretty_snapshot {
    ($r:expr) => {
        let s = serde_yaml::to_string(&$r).unwrap();
        insta::assert_snapshot!(s);
    };
}

const SNAPSHOT_TRIPLE: &str = "x86_64-unknown-linux-gnu";

// Written out instead of asking LLVM's X86 backend, so the tests don't need an LLVM build that
// includes that backend.
const SNAPSHOT_DATA_LAYOUT: &str =
    "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";

/// Create a code generation context for a fixed target, so IR snapshots don't depend on the host.
pub fn snapshot_codegen_context<'ctx>(
    llvm_ctx: &'ctx Context,
    mod_name: &str,
) -> CodeGenContext<'ctx> {
    let layout = TargetData::create(SNAPSHOT_DATA_LAYOUT).get_data_layout();
    CodeGenContext::with_layout(
        llvm_ctx,
        mod_name,
        &TargetTriple::create(SNAPSHOT_TRIPLE),
        &layout,
    )
}

/// Read the bytes of a string in libcluck's layout: an `i64` size, then that many bytes.
///
/// # Safety
///
/// `address` must point to a live string in that layout, such as a literal in a JIT that is still
/// running.
pub unsafe fn string_bytes<'a>(address: u64) -> &'a [u8] {
    let header = address as usize as *const i64;
    let size =
        usize::try_from(unsafe { header.read() }).expect("string size should not be negative");
    unsafe { std::slice::from_raw_parts(header.add(1).cast::<u8>(), size) }
}

/// Stands in for libcluck's `CLU_RT_bad_status` in a JIT. No compiled routine should ever return
/// a status its caller doesn't expect, so reaching this is a compiler bug.
extern "C" fn jit_bad_status(status: u32) -> ! {
    eprintln!("cluck: internal error: invalid status {status}");
    std::process::abort();
}

/// Start a JIT for a module, with libcluck's call-site hooks mapped to stand-ins.
pub fn jit_engine<'ctx>(module: &Module<'ctx>) -> ExecutionEngine<'ctx> {
    // Single-module JIT tests look up entries by name without reconstructing their CLU types.
    for function in module.get_functions() {
        let name = function.get_name().to_string_lossy().into_owned();
        if !name.starts_with("CLU_v1_proc_") && !name.starts_with("CLU_v1_iter_") {
            continue;
        }
        if let Some((base, hash)) = name.rsplit_once('$')
            && hash.len() == 16
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            function.as_global_value().set_name(base);
        }
    }
    let engine = module
        .create_jit_execution_engine(OptimizationLevel::None)
        .expect("JIT should start");
    if let Some(function) = module.get_function("CLU_RT_bad_status") {
        engine.add_global_mapping(&function, jit_bad_status as *const () as usize);
    }
    engine
}

/// Compile `src` for the host, JIT it, and hand the engine to `run`.
pub fn with_jit(src: &str, run: impl FnOnce(&ExecutionEngine)) {
    let llvm_ctx = Context::create();
    let codegen_ctx =
        CodeGenContext::new(&llvm_ctx, "clu_module", &crate::back_end::setup_target());
    let (module, _) = analyze_str(src);
    crate::codegen::CodeGen::codegen(&module.expect("source should analyze"), &codegen_ctx)
        .expect("source should compile");
    codegen_ctx
        .module
        .verify()
        .expect("generated module should verify");
    run(&jit_engine(&codegen_ctx.module));
}

/// The number of slots in the outcome buffer that tests pass to compiled routines.
pub const TEST_SLOTS: usize = 16;

/// Call a compiled routine through `call`, which is passed an outcome buffer of `TEST_SLOTS`
/// slots, and return its status and every slot.
pub fn call_with_slots(call: impl FnOnce(*mut u64) -> u32) -> (u32, [u64; TEST_SLOTS]) {
    let mut slots = [0; TEST_SLOTS];
    let status = call(slots.as_mut_ptr());
    (status, slots)
}

/// Call a compiled routine through `call`, which is passed an outcome buffer of `TEST_SLOTS`
/// slots, and return every slot once it has returned normally.
pub fn slots_returned_by(call: impl FnOnce(*mut u64) -> u32) -> [u64; TEST_SLOTS] {
    let (status, slots) = call_with_slots(call);
    assert_eq!(status, 0, "the routine should return normally");
    slots
}

/// Like `slots_returned_by`, for a routine with one result.
pub fn returned_by(call: impl FnOnce(*mut u64) -> u32) -> u64 {
    slots_returned_by(call)[0]
}

/// Look up a compiled CLU procedure in a JIT, as a function that takes no arguments, returns
/// normally, and gives slot 0 of its outcome buffer.
///
/// # Safety
///
/// The procedure must take no arguments and have at most `TEST_SLOTS` results.
pub unsafe fn proc0<'a>(engine: &'a ExecutionEngine, name: &str) -> impl Fn() -> u64 + use<'a> {
    let function = unsafe {
        engine
            .get_function::<unsafe extern "C" fn(*mut u64) -> u32>(&proc_symbol(name))
            .expect("the procedure should be defined")
    };
    move || returned_by(|out| unsafe { function.call(out) })
}

/// Like `proc0`, for a procedure with one argument.
///
/// # Safety
///
/// The procedure must take one argument whose LLVM type matches `A`, and have at most
/// `TEST_SLOTS` results.
pub unsafe fn proc1<'a, A: Copy + 'a>(
    engine: &'a ExecutionEngine,
    name: &str,
) -> impl Fn(A) -> u64 + use<'a, A> {
    let function = unsafe {
        engine
            .get_function::<unsafe extern "C" fn(*mut u64, A) -> u32>(&proc_symbol(name))
            .expect("the procedure should be defined")
    };
    move |a| returned_by(|out| unsafe { function.call(out, a) })
}

/// Like `proc1`, returning the status and all outcome slots instead of asserting normal return.
///
/// # Safety
///
/// The procedure must take one argument whose LLVM type matches `A`, and write at most
/// `TEST_SLOTS` slots.
pub unsafe fn proc1_outcome<'a, A: Copy + 'a>(
    engine: &'a ExecutionEngine,
    name: &str,
) -> impl Fn(A) -> (u32, [u64; TEST_SLOTS]) + use<'a, A> {
    let function = unsafe {
        engine
            .get_function::<unsafe extern "C" fn(*mut u64, A) -> u32>(&proc_symbol(name))
            .expect("the procedure should be defined")
    };
    move |a| call_with_slots(|out| unsafe { function.call(out, a) })
}

/// Like `proc0`, for a procedure with two arguments.
///
/// # Safety
///
/// The procedure must take two arguments whose LLVM types match `A` and `B`, and have at most
/// `TEST_SLOTS` results.
pub unsafe fn proc2<'a, A: Copy + 'a, B: Copy + 'a>(
    engine: &'a ExecutionEngine,
    name: &str,
) -> impl Fn(A, B) -> u64 + use<'a, A, B> {
    let function = unsafe {
        engine
            .get_function::<unsafe extern "C" fn(*mut u64, A, B) -> u32>(&proc_symbol(name))
            .expect("the procedure should be defined")
    };
    move |a, b| returned_by(|out| unsafe { function.call(out, a, b) })
}

/// Like `proc2`, returning the status and all outcome slots instead of asserting normal return.
///
/// # Safety
///
/// The procedure must take two arguments whose LLVM types match `A` and `B`, and write at most
/// `TEST_SLOTS` slots.
pub unsafe fn proc2_outcome<'a, A: Copy + 'a, B: Copy + 'a>(
    engine: &'a ExecutionEngine,
    name: &str,
) -> impl Fn(A, B) -> (u32, [u64; TEST_SLOTS]) + use<'a, A, B> {
    let function = unsafe {
        engine
            .get_function::<unsafe extern "C" fn(*mut u64, A, B) -> u32>(&proc_symbol(name))
            .expect("the procedure should be defined")
    };
    move |a, b| call_with_slots(|out| unsafe { function.call(out, a, b) })
}
