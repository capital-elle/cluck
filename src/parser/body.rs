//! Parse bodies and routine bodies as equates, optional own variables, and statements.

use crate::lex::{Token, TokenStream};

use super::{
    ast::{self, Body, RoutineBody},
    equate::parse_equate_list,
    statement::{parse_basic_statement, parse_statement},
    ParseError,
};

/// Parse a body as its equates followed by a sequence of statements.
pub fn parse_body(ts: &mut TokenStream) -> Result<Body, ParseError> {
    let equates = parse_equate_list(ts)?;
    let statements = parse_statements(ts)?;
    Ok(Body {
        equates,
        statements,
    })
}

/// Parse a routine body — the core of a procedure or iterator:
/// routine_body = { equate }
///                { own_var }
///                { statement }
pub fn parse_routine_body(ts: &mut TokenStream) -> Result<RoutineBody, ParseError> {
    let equates = parse_equate_list(ts)?;
    let own_vars = parse_own_vars(ts)?;
    let statements = parse_statements(ts)?;
    Ok(RoutineBody {
        equates,
        own_vars,
        statements,
    })
}

// Stops at any token that cannot start a statement (such as `end`, `else`, or EOF); the enclosing
// construct is responsible for checking its closing delimiter and reporting EOF.
fn parse_statements(ts: &mut TokenStream) -> Result<Vec<ast::SpannedStatement>, ParseError> {
    let mut statements = Vec::new();
    while let Some(stmt) = parse_statement(ts)? {
        statements.push(stmt);
    }
    Ok(statements)
}

/// Parse the `{ own_var }` list of a routine or cluster body.
pub(super) fn parse_own_vars(
    ts: &mut TokenStream,
) -> Result<Vec<ast::SpannedStatement>, ParseError> {
    let mut own_vars = Vec::new();
    while ts.is_next(&Token::Own) {
        own_vars.push(parse_own_var(ts)?);
    }
    Ok(own_vars)
}

/// Parse `own` followed by one of the three declaration forms:
/// own_var = "own" decl
///         | "own" idn ":" type_spec ":=" expression
///         | "own" decl, ... ":=" invocation
fn parse_own_var(ts: &mut TokenStream) -> Result<ast::SpannedStatement, ParseError> {
    let span = ts.current_span();
    ts.advance();
    let not_a_declaration =
        || ParseError::ParseFailed("an own variable must be a declaration".to_owned()).at(span);
    // Check before delegating, so that `own own x` or `own limit = 10` reports this error rather
    // than one about wherever parse_statement happens to stop.
    if !matches!(
        ts.peek_n(2),
        [Token::Identifier(_), Token::Colon | Token::Comma]
    ) {
        return Err(not_a_declaration());
    }
    let declaration = parse_basic_statement(ts)?.map(|statement| statement.node);
    match declaration {
        Some(
            node @ (ast::Statement::Decl { .. }
            | ast::Statement::InitializeVariable { .. }
            | ast::Statement::DeclInitInvocation { .. }),
        ) => Ok(ast::Spanned::new(node, span)),
        _ => Err(not_a_declaration()),
    }
}
