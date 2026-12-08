//! Check that compiling a file reports where each kind of error is. Each stage's fixture
//! snapshots record where its own errors point, so these only cover the path that reads a file.

use std::path::{Path, PathBuf};

use clap::Parser;
use cluck::lex::token::lex_src_or_die;
use cluck::parser::parse_module;
use cluck::semantic::{
    analyzer::Analyzer,
    library::{Library, LibraryError},
};
use cluck::{front_end, Cli};

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn default_cli() -> Cli {
    Cli::try_parse_from(["cluck"]).expect("default CLI arguments should parse")
}

#[test]
fn lexical_errors_include_the_production_source_span() {
    let error = front_end::process_file(
        &fixture("src/lex/test_inputs/bad/bad_idn.clu"),
        &default_cli(),
    )
    .expect_err("fixture should fail lexing");

    insta::assert_snapshot!(error, @"lexical error: invalid identifier '4foo' (identifiers cannot start with a digit) at line 1, columns 1-5");
}

#[test]
fn parse_errors_include_the_production_source_span() {
    let error = front_end::process_file(
        &fixture("src/parser/test_inputs/bad_inputs/bad_arg_list.clu"),
        &default_cli(),
    )
    .expect_err("fixture should fail parsing");

    insta::assert_snapshot!(error, @"parse error: unexpected token ), expected type specifier at line 1, columns 17-18");
}

#[test]
fn equate_file_errors_include_the_production_source_span() {
    let error = front_end::process_equate_file(
        &fixture("src/parser/test_inputs/equate_files/bad/stray_token.equ"),
        &default_cli(),
    )
    .expect_err("fixture should fail parsing");

    insta::assert_snapshot!(error, @"parse error: unexpected token 200, expected equate at line 1, columns 16-19");
}

#[test]
fn semantic_errors_use_the_production_source_span() {
    let path = fixture("src/semantic/test_inputs/bad/undefined_variable.clu");
    let ast = front_end::process_file(&path, &default_cli())
        .expect("fixture should lex and parse")
        .expect("normal compilation should produce an AST");
    let mut library = Library::new();
    let error = match library.process_module(&path.to_string_lossy(), &ast) {
        Ok(()) => Analyzer::new(&path.to_string_lossy(), &library)
            .analyze(&ast)
            .expect_err("fixture should fail semantic analysis"),
        Err(LibraryError::Semantic(error)) => error,
        Err(error) => panic!("fixture should build a library entry: {error}"),
    };

    insta::assert_snapshot!(error, @"undefined symbol 'bar' at line 2, columns 3-6");
}

#[test]
fn ast_equality_ignores_span_provenance() {
    let path = fixture("src/parser/test_inputs/good_inputs/simple_proc.clu");
    let source = std::fs::read_to_string(&path).expect("fixture should be readable");
    let spanned = front_end::process_file(&path, &default_cli())
        .expect("fixture should parse")
        .expect("normal compilation should produce an AST");

    let mut unspanned_tokens = cluck::lex::TokenStream::new(lex_src_or_die(&source));
    let unspanned = parse_module(&mut unspanned_tokens).expect("fixture should parse");

    assert_eq!(spanned, unspanned);
}
