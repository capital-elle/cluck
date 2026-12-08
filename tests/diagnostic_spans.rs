use std::path::{Path, PathBuf};

use clap::Parser;
use cluck::lex::token::lex_src_or_die;
use cluck::parser::parse_module;
use cluck::semantic::{
    analyzer::Analyzer,
    error::SemanticError,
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
fn returns_list_errors_point_at_the_token_after_a_type() {
    let error = front_end::process_file(
        &fixture("src/parser/test_inputs/bad_inputs/returns_missing_comma.clu"),
        &default_cli(),
    )
    .expect_err("fixture should fail parsing");

    insta::assert_snapshot!(error, @"parse error: unexpected token bool, expected comma or right paren at line 1, columns 25-29");
}

#[test]
fn returns_list_cut_off_after_a_type_reports_the_end_of_file() {
    let error = front_end::process_file(
        &fixture("src/parser/test_inputs/bad_inputs/returns_eof_after_type.clu"),
        &default_cli(),
    )
    .expect_err("fixture should fail parsing");

    insta::assert_snapshot!(error, @"parse error: unexpected end of file at line 1, columns 24-24");
}

#[test]
fn returns_list_cut_off_after_a_comma_reports_the_end_of_file() {
    let error = front_end::process_file(
        &fixture("src/parser/test_inputs/bad_inputs/returns_eof_after_comma.clu"),
        &default_cli(),
    )
    .expect_err("fixture should fail parsing");

    insta::assert_snapshot!(error, @"parse error: unexpected end of file at line 1, columns 25-25");
}

#[test]
fn return_list_errors_point_at_the_token_after_a_value() {
    let error = front_end::process_file(
        &fixture("src/parser/test_inputs/bad_inputs/return_missing_second_comma.clu"),
        &default_cli(),
    )
    .expect_err("fixture should fail parsing");

    insta::assert_snapshot!(error, @"parse error: unexpected token 3, expected comma or right paren at line 2, columns 16-17");
}

#[test]
fn multiple_target_separator_errors_point_at_the_separator() {
    let error = front_end::process_file(
        &fixture("src/parser/test_inputs/bad_inputs/multi_assign_equals.clu"),
        &default_cli(),
    )
    .expect_err("fixture should fail parsing");

    insta::assert_snapshot!(error, @"parse error: unexpected token =, expected ':' or ':=' at line 2, columns 8-9");
}

#[test]
fn declaration_list_initializer_errors_cover_the_whole_right_side() {
    for (relative, expected) in [
        (
            "src/parser/test_inputs/bad_inputs/multi_decl_init_parenthesized_call.clu",
            "parse error: parse failed: a declaration list can only be initialized by an invocation at line 2, columns 16-21",
        ),
        (
            "src/parser/test_inputs/bad_inputs/multi_decl_init_call_list.clu",
            "parse error: parse failed: a declaration list can only be initialized by an invocation at line 2, columns 16-24",
        ),
    ] {
        let error = front_end::process_file(&fixture(relative), &default_cli())
            .expect_err("fixture should fail parsing");
        assert_eq!(error.to_string(), expected, "{relative}");
    }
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

fn semantic_error(relative: &str) -> SemanticError {
    let path = fixture(relative);
    let ast = front_end::process_file(&path, &default_cli())
        .expect("fixture should lex and parse")
        .expect("normal compilation should produce an AST");
    let mut library = Library::new();
    match library.process_module(&path.to_string_lossy(), &ast) {
        Ok(()) => {}
        // Building the library runs some semantic checks, so their errors are reported there.
        Err(LibraryError::Semantic(error)) => return error,
        Err(error) => panic!("fixture should build a library entry: {error}"),
    }

    Analyzer::new(&path.to_string_lossy(), &library)
        .analyze(&ast)
        .expect_err("fixture should fail semantic analysis")
}

#[test]
fn an_equate_of_a_lone_name_points_at_the_name() {
    let error = semantic_error("src/semantic/test_inputs/bad/equate_name_undefined.clu");

    insta::assert_snapshot!(error, @"undefined symbol 'missing' at line 2, columns 14-21");
}

#[test]
fn semantic_errors_use_the_offending_expression_span() {
    let error = semantic_error("src/semantic/test_inputs/bad/undefined_variable.clu");

    insta::assert_snapshot!(error, @"undefined symbol 'bar' at line 2, columns 3-6");
}

#[test]
fn return_type_errors_point_at_the_mismatched_value() {
    let error = semantic_error("src/semantic/test_inputs/bad/return_second_value_mismatch.clu");

    insta::assert_snapshot!(error, @"type mismatch: expected Bool, got Int at line 2, columns 14-15");
}

#[test]
fn return_values_are_checked_left_to_right() {
    let error =
        semantic_error("src/semantic/test_inputs/bad/return_values_checked_left_to_right.clu");

    insta::assert_snapshot!(error, @"type mismatch: expected Int, got Bool at line 2, columns 11-15");
}

#[test]
fn return_count_errors_point_at_the_nested_return() {
    let error = semantic_error("src/semantic/test_inputs/bad/return_count_mismatch_nested.clu");

    insta::assert_snapshot!(error, @"wrong number of return values: expected 2, got 1 at line 4, columns 7-13");
}

#[test]
fn multiple_result_call_errors_point_at_the_inner_call() {
    let error = semantic_error("src/semantic/test_inputs/bad/two_result_call_as_argument.clu");

    insta::assert_snapshot!(error, @"'pair' returns 2 values, but a call used as an expression must return exactly one at line 10, columns 16-22");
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
    let error =
        semantic_error("src/semantic/test_inputs/bad/array_constructor_element_mismatch.clu");

    insta::assert_snapshot!(error, @"type mismatch: expected Int, got Bool at line 2, columns 39-43");
}

#[test]
fn field_constructor_errors_point_at_the_offending_value_or_constructor() {
    let wrong_type =
        semantic_error("src/semantic/test_inputs/bad/field_constructor_wrong_type.clu");
    insta::assert_snapshot!(wrong_type, @"type mismatch: expected Int, got Bool at line 4, columns 33-37");

    let missing =
        semantic_error("src/semantic/test_inputs/bad/field_constructor_missing_field.clu");
    insta::assert_snapshot!(missing, @"missing field 'x' for type Record({x: Int, y: Int, z: Int}) at line 4, columns 17-29");
}

#[test]
fn unknown_operation_errors_point_at_the_call() {
    let error = semantic_error("src/semantic/test_inputs/bad/type_operation_unknown_scalar.clu");

    insta::assert_snapshot!(error, @"type Int has no operation 'nosuch' at line 2, columns 15-31");
}

#[test]
fn unknown_operation_statements_point_at_the_statement() {
    let error = semantic_error("src/semantic/test_inputs/bad/type_operation_unknown_statement.clu");

    insta::assert_snapshot!(error, @"type Int has no operation 'nosuch' at line 2, columns 5-8");
}

#[test]
fn element_update_errors_point_at_the_offending_operand() {
    let no_store = semantic_error("src/semantic/test_inputs/bad/index_update_string.clu");
    insta::assert_snapshot!(no_store, @"type String has no operation 'store' at line 2, columns 5-6");

    let index = semantic_error("src/semantic/test_inputs/bad/index_update_non_int.clu");
    insta::assert_snapshot!(index, @"type mismatch: expected Int, got Bool at line 2, columns 8-12");

    let value = semantic_error("src/semantic/test_inputs/bad/index_update_value_type.clu");
    insta::assert_snapshot!(value, @"type mismatch: expected Int, got Bool at line 2, columns 14-18");
}

#[test]
fn type_operation_argument_count_errors_point_at_the_call() {
    let error =
        semantic_error("src/semantic/test_inputs/bad/type_operation_too_many_arguments.clu");

    insta::assert_snapshot!(error, @"'array$create' takes 1 arguments, but was given 2 at line 2, columns 22-45");
}

#[test]
fn type_operation_argument_type_errors_point_at_the_argument() {
    let error =
        semantic_error("src/semantic/test_inputs/bad/type_operation_wrong_argument_type.clu");

    insta::assert_snapshot!(error, @"type mismatch: expected Int, got Bool at line 2, columns 40-44");
}

#[test]
fn type_operation_statement_argument_type_errors_point_at_the_argument() {
    let error = semantic_error(
        "src/semantic/test_inputs/bad/type_operation_wrong_argument_type_statement.clu",
    );

    insta::assert_snapshot!(error, @"type mismatch: expected Int, got String at line 2, columns 23-28");
}

#[test]
fn proc_expression_argument_count_errors_point_at_the_call() {
    let error =
        semantic_error("src/semantic/test_inputs/bad/proc_expression_too_many_arguments.clu");

    insta::assert_snapshot!(error, @"'f' takes 1 arguments, but was given 2 at line 6, columns 13-29");
}

#[test]
fn proc_expression_argument_type_errors_point_at_the_argument() {
    let error =
        semantic_error("src/semantic/test_inputs/bad/proc_expression_wrong_argument_type.clu");

    insta::assert_snapshot!(error, @"type mismatch: expected Int, got Bool at line 6, columns 26-31");
}

#[test]
fn proc_statement_argument_type_errors_point_at_the_argument() {
    let error =
        semantic_error("src/semantic/test_inputs/bad/proc_statement_wrong_argument_type.clu");

    insta::assert_snapshot!(error, @"type mismatch: expected Array(Int), got Array(Bool) at line 6, columns 12-30");
}

#[test]
fn duplicate_formal_parameter_errors_point_at_the_procedure() {
    let error = semantic_error("src/semantic/test_inputs/bad/duplicate_param_across_decls.clu");

    insta::assert_snapshot!(error, @"duplicate symbol 'a' at line 1, columns 1-2");
}

#[test]
fn formal_parameter_redeclaring_procedure_name_points_at_the_procedure() {
    let error = semantic_error("src/semantic/test_inputs/bad/param_redeclares_proc_name.clu");

    insta::assert_snapshot!(error, @"duplicate symbol 'f' at line 1, columns 1-2");
}

#[test]
fn local_variable_redeclaring_procedure_name_points_at_the_declaration() {
    let error = semantic_error("src/semantic/test_inputs/bad/local_redeclares_proc_name.clu");

    insta::assert_snapshot!(error, @"duplicate symbol 'f' at line 2, columns 5-6");
}

#[test]
fn own_variable_errors_point_at_the_own_declaration() {
    for (relative, expected) in [
        (
            "src/semantic/test_inputs/bad/own_type_mismatch.clu",
            "type mismatch: expected Int, got String at line 2, columns 5-8",
        ),
        (
            "src/semantic/test_inputs/bad/own_duplicate_own.clu",
            "duplicate symbol 'n' at line 3, columns 5-8",
        ),
    ] {
        assert_eq!(semantic_error(relative).to_string(), expected, "{relative}");
    }
}

#[test]
fn multi_assign_list_item_type_mismatch_points_at_offending_expression() {
    let error = semantic_error("src/semantic/test_inputs/bad/multi_assign_type_mismatch.clu");

    insta::assert_snapshot!(error, @"type mismatch: expected Bool, got Int at line 4, columns 16-17");
}

#[test]
fn multi_assign_call_in_list_points_at_the_call() {
    let error = semantic_error("src/semantic/test_inputs/bad/multi_assign_call_in_list.clu");

    insta::assert_snapshot!(error, @"'divmod' returns 2 values, but a call used as an expression must return exactly one at line 7, columns 13-25");
}

#[test]
fn misplaced_equate_errors_point_at_the_equate() {
    for (relative, expected) in [
        (
            "src/parser/test_inputs/bad_inputs/equate_after_statement.clu",
            "parse error: parse failed: equates must appear at the start of a body at line 3, columns 3-8",
        ),
        (
            "src/parser/test_inputs/bad_inputs/equate_after_statement_in_block.clu",
            "parse error: parse failed: equates must appear at the start of a body at line 4, columns 5-10",
        ),
    ] {
        let error = front_end::process_file(&fixture(relative), &default_cli())
            .expect_err("fixture should fail parsing");
        assert_eq!(error.to_string(), expected, "{relative}");
    }
}

#[test]
fn misplaced_own_errors_point_at_the_own() {
    for (relative, expected) in [
        (
            "src/parser/test_inputs/bad_inputs/own_after_statement.clu",
            "parse error: parse failed: own variables must appear after the equates at the start of a routine body at line 3, columns 5-8",
        ),
        (
            "src/parser/test_inputs/bad_inputs/own_in_block.clu",
            "parse error: parse failed: own variables must appear after the equates at the start of a routine body at line 3, columns 9-12",
        ),
        (
            "src/parser/test_inputs/bad_inputs/own_assignment.clu",
            "parse error: parse failed: an own variable must be a declaration at line 2, columns 5-8",
        ),
    ] {
        let error = front_end::process_file(&fixture(relative), &default_cli())
            .expect_err("fixture should fail parsing");
        assert_eq!(error.to_string(), expected, "{relative}");
    }
}

#[test]
fn equate_value_errors_point_at_the_offending_token() {
    for (relative, expected) in [
        (
            "src/parser/test_inputs/bad_inputs/equate_missing_value.clu",
            "parse error: unexpected token ;, expected expression at line 2, columns 11-12",
        ),
        (
            "src/parser/test_inputs/bad_inputs/type_equate_unclosed_bracket.clu",
            "parse error: unexpected token x, expected ] at line 3, columns 3-4",
        ),
    ] {
        let error = front_end::process_file(&fixture(relative), &default_cli())
            .expect_err("fixture should fail parsing");
        assert_eq!(error.to_string(), expected, "{relative}");
    }
}

#[test]
fn equate_errors_point_at_the_offending_source() {
    for (relative, expected) in [
        (
            "src/semantic/test_inputs/bad/equate_assign.clu",
            "cannot assign to constant 'limit' at line 3, columns 5-10",
        ),
        (
            "src/semantic/test_inputs/bad/equate_duplicate.clu",
            "duplicate symbol 'limit' at line 3, columns 5-15",
        ),
        (
            "src/semantic/test_inputs/bad/equate_cycle_mutual.clu",
            "equate 'a' depends on itself at line 3, columns 9-10",
        ),
        (
            "src/semantic/test_inputs/bad/equate_uses_param.clu",
            "'x' cannot be used in a constant expression at line 2, columns 13-14",
        ),
        (
            "src/semantic/test_inputs/bad/equate_int_divide_by_zero.clu",
            "constant evaluation failed: int$div signals zero_divide at line 2, columns 13-18",
        ),
        (
            "src/semantic/test_inputs/bad/equate_error_in_forward_reference.clu",
            "constant evaluation failed: int$div signals zero_divide at line 3, columns 13-18",
        ),
        (
            "src/semantic/test_inputs/bad/equate_type_mismatch_in_skipped_cand.clu",
            "type mismatch: expected Int, got Bool at line 2, columns 28-32",
        ),
        (
            "src/semantic/test_inputs/bad/equate_cand_non_bool_lhs.clu",
            "type mismatch: expected Bool, got Int at line 2, columns 9-10",
        ),
        (
            "src/semantic/test_inputs/bad/equate_cand_non_bool_rhs.clu",
            "type mismatch: expected Bool, got Int at line 2, columns 21-26",
        ),
        (
            "src/semantic/test_inputs/bad/equate_conflicts_with_external_call.clu",
            "duplicate symbol 'helper' at line 7, columns 9-19",
        ),
    ] {
        assert_eq!(semantic_error(relative).to_string(), expected, "{relative}");
    }
}

#[test]
fn parenthesized_equate_span_includes_closing_paren() {
    let source = "start_up = proc()\n  limit = (10);\nend start_up\n";
    let tokens = cluck::lex::token::lex_src(source)
        .spanned()
        .map(|(token, range)| cluck::lex::SpannedToken {
            token: token.expect("source should lex"),
            span: cluck::lex::SourceSpan::from_byte_range(source, range),
        })
        .collect();
    let ast = parse_module(&mut cluck::lex::TokenStream::from_spanned(tokens))
        .expect("source should parse");
    let cluck::parser::ast::TopLevelItem::Procedure(proc) = &ast.components[0].node;
    let span = proc.body.equates[0].span.expect("equate span");
    assert_eq!(span.to_string(), "line 2, columns 3-15");
}

#[test]
fn module_equate_parse_errors_point_at_the_offending_token_or_eof() {
    for (name, expected) in [
        (
            "module_equate_without_procedure",
            "unexpected end of file at line 1, columns 15-15",
        ),
        (
            "module_equate_without_procedure_after_semi",
            "unexpected end of file at line 1, columns 16-16",
        ),
        (
            "module_equate_truncated",
            "unexpected end of file at line 1, columns 11-11",
        ),
        (
            "module_equate_after_procedure",
            "unexpected token 100, expected proc at line 2, columns 12-15",
        ),
        (
            "module_equate_missing_value",
            "unexpected token ;, expected expression at line 1, columns 12-13",
        ),
        (
            "module_type_equate_missing_bracket",
            "unexpected token int, expected [ at line 1, columns 12-15",
        ),
    ] {
        let path = fixture(&format!("src/parser/test_inputs/bad_inputs/{name}.clu"));
        let error = front_end::process_file(&path, &default_cli())
            .expect_err("fixture should fail parsing");
        assert_eq!(
            error.to_string(),
            format!("parse error: {expected}"),
            "{name}"
        );
    }
}

#[test]
fn module_equate_semantic_errors_point_at_the_offending_source() {
    for (name, expected) in [
        (
            "module_equate_duplicate",
            "duplicate symbol 'limit' at line 2, columns 1-13",
        ),
        (
            "module_equate_shadowed_by_param",
            "duplicate symbol 'limit' at line 2, columns 1-9",
        ),
        (
            "module_equate_shadows_proc_name",
            "duplicate symbol 'helper' at line 2, columns 1-7",
        ),
        (
            "module_equate_cycle",
            "equate 'a' depends on itself at line 2, columns 5-6",
        ),
        (
            "module_equate_divide_by_zero",
            "constant evaluation failed: int$div signals zero_divide at line 1, columns 9-14",
        ),
    ] {
        let error = semantic_error(&format!("src/semantic/test_inputs/bad/{name}.clu"));
        assert_eq!(error.to_string(), expected, "{name}");
    }
}

#[test]
fn signature_type_errors_point_at_the_procedure() {
    let error = semantic_error("src/semantic/test_inputs/bad/signature_unknown_type.clu");

    insta::assert_snapshot!(error, @"undefined symbol 'nosuch' at line 4, columns 1-7");
}

#[test]
fn type_equate_errors_point_at_the_offending_source() {
    for (name, expected) in [
        (
            "type_equate_cycle",
            "equate 'a' depends on itself at line 2, columns 1-13",
        ),
        (
            "type_equate_used_as_value",
            "'ai' is a type, not a value at line 4, columns 15-17",
        ),
        (
            "constant_equate_used_as_type",
            "'limit' is not a type at line 4, columns 5-6",
        ),
    ] {
        let error = semantic_error(&format!("src/semantic/test_inputs/bad/{name}.clu"));
        assert_eq!(error.to_string(), expected, "{name}");
    }
}

#[test]
fn leading_iter_and_cluster_headers_still_expect_proc() {
    for (source, expected) in [
        (
            "count = iter(n: int) yields (int) end count",
            "unexpected token iter, expected proc at line 1, columns 9-13",
        ),
        (
            "bag = cluster is create end bag",
            "unexpected token cluster, expected proc at line 1, columns 7-14",
        ),
        (
            "limit = 1 + 2",
            "unexpected end of file at line 1, columns 14-14",
        ),
        (
            "limit = -",
            "unexpected end of file at line 1, columns 10-10",
        ),
    ] {
        let tokens = cluck::lex::token::lex_src(source)
            .spanned()
            .map(|(token, range)| cluck::lex::SpannedToken {
                token: token.expect("source should lex"),
                span: cluck::lex::SourceSpan::from_byte_range(source, range),
            })
            .collect();
        let error = parse_module(&mut cluck::lex::TokenStream::from_spanned(tokens))
            .expect_err("source should fail parsing");
        assert_eq!(error.to_string(), expected, "{source}");
    }
}

#[test]
fn equate_file_errors_point_at_the_offending_token() {
    for (name, expected) in [
        (
            "procedure_definition",
            "module 'helper' cannot be defined in an equate file at line 2, columns 1-7",
        ),
        (
            "stray_token",
            "unexpected token 200, expected equate at line 1, columns 16-19",
        ),
        (
            "statement",
            "unexpected token max_size, expected equate at line 1, columns 1-9",
        ),
        (
            "missing_value",
            "unexpected end of file at line 1, columns 11-11",
        ),
    ] {
        let source = std::fs::read_to_string(fixture(&format!(
            "src/parser/test_inputs/equate_files/bad/{name}.equ"
        )))
        .unwrap();
        let tokens = cluck::lex::token::lex_src(&source)
            .spanned()
            .map(|(token, range)| cluck::lex::SpannedToken {
                token: token.expect("source should lex"),
                span: cluck::lex::SourceSpan::from_byte_range(&source, range),
            })
            .collect();
        let error =
            cluck::parser::parse_equate_file(&mut cluck::lex::TokenStream::from_spanned(tokens))
                .expect_err("fixture should fail parsing");
        assert_eq!(error.to_string(), expected, "{name}");
    }
}

#[test]
fn real_literal_range_errors_point_at_the_literal() {
    for (name, expected) in [
        (
            "real_literal_overflow",
            "real literal overflows at line 2, columns 16-23",
        ),
        (
            "real_literal_underflow",
            "real literal underflows at line 2, columns 27-35",
        ),
        (
            "real_literal_underflow_to_zero",
            "real literal underflows at line 2, columns 16-24",
        ),
        (
            "real_literal_underflow_in_skipped_cand",
            "real literal underflows at line 2, columns 28-36",
        ),
        (
            "equate_real_literal_overflow",
            "real literal overflows at line 2, columns 13-20",
        ),
        (
            "equate_real_literal_underflow",
            "real literal underflows at line 2, columns 13-21",
        ),
        (
            "equate_real_literal_underflow_to_zero",
            "real literal underflows at line 2, columns 12-20",
        ),
        (
            "equate_real_literal_overflow_in_skipped_cor",
            "real literal overflows at line 2, columns 22-29",
        ),
    ] {
        let error = semantic_error(&format!("src/semantic/test_inputs/bad/{name}.clu"));
        assert_eq!(error.to_string(), expected, "{name}");
    }
}

#[test]
fn operator_errors_point_at_the_offending_expression() {
    for (name, expected) in [
        (
            "operator_not_int",
            "type Int has no operation 'not' at line 2, columns 13-15",
        ),
        (
            "operator_real_mod",
            "type Real has no operation 'mod' at line 2, columns 13-23",
        ),
        (
            "operator_bool_not_less_than",
            "type Bool has no operation 'lt' at line 4, columns 13-19",
        ),
        (
            "operator_cand_non_bool_lhs",
            "type mismatch: expected Bool, got Int at line 2, columns 13-14",
        ),
        (
            "operator_cor_non_bool_rhs",
            "type mismatch: expected Bool, got Int at line 2, columns 23-24",
        ),
        (
            "implicit_cast",
            "type mismatch: expected Real, got Int at line 3, columns 24-25",
        ),
    ] {
        let error = semantic_error(&format!("src/semantic/test_inputs/bad/{name}.clu"));
        assert_eq!(error.to_string(), expected, "{name}");
    }
}

#[test]
fn field_read_errors_point_at_the_offending_expression() {
    for (name, expected) in [
        (
            "field_read_unknown_field_record",
            "type Record({x: Int, y: Int}) has no field 'z' at line 4, columns 13-16",
        ),
        (
            "field_read_unknown_field_struct",
            "type Struct({x: Int, y: Int}) has no field 'z' at line 4, columns 13-16",
        ),
        (
            "field_read_non_record",
            "type Int has no operation 'get_x' at line 2, columns 13-16",
        ),
        (
            "field_read_in_equate_forward_ref",
            "type Int has no operation 'get_x' at line 2, columns 9-12",
        ),
        (
            "field_read_in_equate_cycle",
            "equate 'a' depends on itself at line 2, columns 9-12",
        ),
    ] {
        let error = semantic_error(&format!("src/semantic/test_inputs/bad/{name}.clu"));
        assert_eq!(error.to_string(), expected, "{name}");
    }
}

#[test]
fn field_update_errors_point_at_the_offending_statement_or_value() {
    for (name, expected) in [
        (
            "field_update_struct",
            "type Struct({x: Int, y: Int}) has no operation 'set_x' at line 4, columns 5-6",
        ),
        (
            "field_update_unknown_field",
            "type Record({x: Int, y: Int}) has no field 'z' at line 4, columns 5-6",
        ),
        (
            "field_update_wrong_value_type",
            "type mismatch: expected Int, got Bool at line 4, columns 12-16",
        ),
        (
            "field_update_non_record",
            "type Int has no operation 'set_x' at line 2, columns 5-6",
        ),
    ] {
        let error = semantic_error(&format!("src/semantic/test_inputs/bad/{name}.clu"));
        assert_eq!(error.to_string(), expected, "{name}");
    }
}

#[test]
fn sequence_constructor_errors_point_at_the_offending_expression() {
    for (name, expected) in [
        (
            "sequence_constructor_low_bound",
            "a sequence constructor takes no low bound at line 2, columns 40-41",
        ),
        (
            "sequence_constructor_element_mismatch",
            "type mismatch: expected Int, got String at line 2, columns 43-48",
        ),
    ] {
        let error = semantic_error(&format!("src/semantic/test_inputs/bad/{name}.clu"));
        assert_eq!(error.to_string(), expected, "{name}");
    }
}
