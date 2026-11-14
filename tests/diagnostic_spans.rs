use std::path::{Path, PathBuf};

use clap::Parser;
use cluck::lex::token::lex_src_or_die;
use cluck::parser::parse_module;
use cluck::semantic::{analyzer::Analyzer, library::Library};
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
fn parse_errors_show_literals_as_clu_escapes() {
    let error = front_end::process_file(
        &fixture("src/parser/test_inputs/bad_inputs/string_literal_as_type.clu"),
        &default_cli(),
    )
    .expect_err("fixture should fail parsing");

    insta::assert_snapshot!(error, @r#"parse error: unexpected token "\303\251\n", expected type specifier at line 1, columns 21-33"#);
}

#[test]
fn semantic_errors_use_the_offending_expression_span() {
    let path = fixture("src/semantic/test_inputs/bad/undefined_variable.clu");
    let ast = front_end::process_file(&path, &default_cli())
        .expect("fixture should lex and parse")
        .expect("normal compilation should produce an AST");
    let mut library = Library::new();
    library
        .process_module(&path.to_string_lossy(), &ast)
        .expect("fixture should build a library entry");

    let error = Analyzer::new(&path.to_string_lossy(), &library)
        .analyze(&ast)
        .expect_err("fixture should fail semantic analysis");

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

#[test]
fn array_constructor_errors_use_the_offending_element_span() {
    let path = fixture("src/semantic/test_inputs/bad/array_constructor_element_mismatch.clu");
    let ast = front_end::process_file(&path, &default_cli())
        .expect("fixture should lex and parse")
        .expect("normal compilation should produce an AST");
    let mut library = Library::new();
    library
        .process_module(&path.to_string_lossy(), &ast)
        .expect("fixture should build a library entry");

    let error = Analyzer::new(&path.to_string_lossy(), &library)
        .analyze(&ast)
        .expect_err("fixture should fail semantic analysis");

    insta::assert_snapshot!(error, @"type mismatch: expected Int, got Bool at line 2, columns 39-43");
}
