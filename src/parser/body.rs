//! Parse bodies and routine bodies as equates, optional own variables, and statements.

use crate::lex::Token;

use super::{
    ParseError, Parser,
    ast::{self, Body, RoutineBody},
    equate::parse_equate_list,
    statement::{parse_basic_statement, parse_statement},
};

/// Parse a body as its equates followed by a sequence of statements.
pub fn parse_body(parser: &mut Parser) -> Result<Body, ParseError> {
    let equates = parse_equate_list(parser.ts)?;
    let statements = parse_statements(parser)?;
    Ok(Body {
        equates,
        statements,
    })
}

/// Parse a routine body — the core of a procedure or iterator:
/// routine_body = { equate }
///                { own_var }
///                { statement }
pub fn parse_routine_body(parser: &mut Parser) -> Result<RoutineBody, ParseError> {
    let equates = parse_equate_list(parser.ts)?;
    let own_vars = parse_own_vars(parser)?;
    let mut statements = parse_statements(parser)?;
    while !parser.at_limit() && parser.skip_unmatched_end() {
        statements.extend(parse_statements(parser)?);
    }
    Ok(RoutineBody {
        equates,
        own_vars,
        statements,
    })
}

// Stops at any token that cannot start a statement (such as `end`, `else`, or EOF); the enclosing
// construct is responsible for checking its closing delimiter and reporting EOF.
fn parse_statements(parser: &mut Parser) -> Result<Vec<ast::SpannedStatement>, ParseError> {
    let mut statements = Vec::new();
    while let Some(stmt) = parse_statement(parser)? {
        statements.push(stmt);
    }
    Ok(statements)
}

/// Parse the `{ own_var }` list of a routine or cluster body.
pub(super) fn parse_own_vars(
    parser: &mut Parser,
) -> Result<Vec<ast::SpannedStatement>, ParseError> {
    let mut own_vars = Vec::new();
    while parser.ts.is_next(&Token::Own) {
        own_vars.push(parse_own_var(parser)?);
    }
    Ok(own_vars)
}

/// Parse `own` followed by one of the three declaration forms:
/// own_var = "own" decl
///         | "own" idn ":" type_spec ":=" expression
///         | "own" decl, ... ":=" invocation
fn parse_own_var(parser: &mut Parser) -> Result<ast::SpannedStatement, ParseError> {
    let span = parser.ts.current_span();
    parser.ts.advance();
    let not_a_declaration =
        || ParseError::ParseFailed("an own variable must be a declaration".to_owned()).at(span);
    // Check before delegating, so that `own own x` or `own limit = 10` reports this error rather
    // than one about wherever parse_statement happens to stop.
    if !matches!(
        parser.ts.peek_n(2),
        [Token::Identifier(_), Token::Colon | Token::Comma]
    ) {
        return Err(not_a_declaration());
    }
    let declaration = parse_basic_statement(parser)?.map(|statement| statement.node);
    match declaration {
        Some(
            node @ (ast::Statement::Decl { .. }
            | ast::Statement::InitializeVariable { .. }
            | ast::Statement::DeclInitInvocation { .. }),
        ) => Ok(ast::Spanned::new(node, span)),
        _ => Err(not_a_declaration()),
    }
}
