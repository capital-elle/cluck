//! Provide helpers for parsing, semantic analysis, fixtures, and snapshot assertions in tests.

use std::path::Path;

use crate::parser::{self, ast, ParseError};
use crate::semantic::{
    analyzer::Analyzer,
    error::SemanticError,
    library::{Library, LibraryError},
    sem_tree,
};

pub fn try_parse_str(src: &str) -> Result<ast::Module, ParseError> {
    let tokens = crate::lex::token::lex_src_or_die(src);
    parser::parse_module(&mut crate::lex::TokenStream::new(tokens))
}

pub fn parse_str(src: &str) -> ast::Module {
    try_parse_str(src).expect("test source should parse")
}

pub fn register_str(
    library: &mut Library,
    module_name: &str,
    src: &str,
) -> Result<ast::Module, LibraryError> {
    let ast = parse_str(src);
    library.process_module(module_name, &ast)?;
    Ok(ast)
}

pub fn analyze_with_library(
    src: &str,
    module_name: &str,
    library: &mut Library,
) -> Result<sem_tree::Module, SemanticError> {
    let ast = register_str(library, module_name, src)
        .expect("test source should register in the library");
    Analyzer::new(module_name, library).analyze(&ast)
}

pub fn analyze_str(src: &str) -> (Result<sem_tree::Module, SemanticError>, Library) {
    let mut library = Library::new();
    let result = analyze_with_library(src, "test_module", &mut library);
    (result, library)
}

pub fn read_sibling_fixture(current_file: &str, relative: impl AsRef<Path>) -> String {
    let current_file = Path::new(env!("CARGO_MANIFEST_DIR")).join(current_file);
    let path = current_file
        .parent()
        .expect("test module should have a parent directory")
        .join(relative);
    std::fs::read_to_string(path).expect("test fixture should be readable")
}

#[macro_export]
macro_rules! assert_pretty_snapshot {
    ($r:expr) => {
        let s = serde_yaml::to_string(&$r).unwrap();
        insta::assert_snapshot!(s);
    };
}
