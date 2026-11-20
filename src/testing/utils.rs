//! Provide helpers for parsing, semantic analysis, code generation, fixtures, and snapshot
//! assertions in tests.

use std::panic::{self, AssertUnwindSafe};
use std::path::Path;

use inkwell::context::Context;
use inkwell::targets::{TargetData, TargetTriple};

use crate::codegen::CodeGenContext;
use crate::parser::{self, ast, ParseError};
use crate::semantic::{
    analyzer::Analyzer,
    error::SemanticError,
    library::{Library, LibraryError},
    sem_tree,
};

/// Parse a source string into a module AST, returning the result or parse error.
pub fn try_parse_str(src: &str) -> Result<ast::Module, ParseError> {
    let tokens = crate::lex::token::lex_src_or_die(src);
    parser::parse_module(&mut crate::lex::TokenStream::new(tokens))
}

/// Parse a source string into a module AST, panicking on parse error.
pub fn parse_str(src: &str) -> ast::Module {
    try_parse_str(src).expect("test source should parse")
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

/// Parse, register, and analyze a module using the given library.
pub fn analyze_with_library(
    src: &str,
    module_name: &str,
    library: &mut Library,
) -> Result<sem_tree::Module, SemanticError> {
    let ast = register_str(library, module_name, src)
        .expect("test source should register in the library");
    Analyzer::new(module_name, library).analyze(&ast)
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
                .is_some_and(|ext| ext.eq_ignore_ascii_case("clu"))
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
    let size = usize::try_from(header.read()).expect("string size should not be negative");
    std::slice::from_raw_parts(header.add(1).cast::<u8>(), size)
}
