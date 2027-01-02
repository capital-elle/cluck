//! Parse bodies and routine bodies as equates, optional own variables, and statements.

use crate::lex::{Token, token::TokenKind};

use super::{
    ParseError, Parser,
    ast::{self, Body, RoutineBody},
    equate::parse_equate,
    recovery::Resume,
    statement::{parse_basic_statement, parse_statement},
};

pub(super) fn parse_branch_body(parser: &mut Parser, owner: TokenKind) -> Result<Body, ParseError> {
    parser.branches.push(owner);
    let body = parse_body(parser);
    parser.branches.pop();
    body
}

pub fn parse_body(parser: &mut Parser) -> Result<Body, ParseError> {
    let equates = parse_body_equates(parser);
    let statements = parse_statements(parser)?;
    Ok(Body {
        equates,
        statements,
    })
}

fn parse_body_equates(parser: &mut Parser) -> Vec<ast::SpannedEquate> {
    let mut equates = Vec::new();
    while let [Token::Identifier(name), Token::Equals] = parser.ts.peek_n(2) {
        if parser.at_limit() || super::definition_header(parser.ts) {
            break;
        }
        let start = parser.ts.position();
        match parse_equate(parser.ts, name.clone()) {
            Ok(equate) => equates.push(equate),
            Err(error) => {
                parser.record(error);
                parser.resume(start, Resume::Equate);
            }
        }
    }
    equates
}

pub fn parse_routine_body(parser: &mut Parser) -> Result<RoutineBody, ParseError> {
    let equates = parse_body_equates(parser);
    let mut own_vars = Vec::new();
    while !parser.at_limit() && parser.ts.is_next(&Token::Own) {
        let start = parser.ts.position();
        match parse_own_var(parser) {
            Ok(var) => own_vars.push(var),
            Err(error) => {
                parser.record(error);
                parser.resume(start, Resume::Statement);
            }
        }
    }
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

fn parse_statements(parser: &mut Parser) -> Result<Vec<ast::SpannedStatement>, ParseError> {
    let mut statements = Vec::new();
    while !parser.at_limit() && !parser.at_body_end() {
        let start = parser.ts.position();
        match parse_statement(parser) {
            Ok(Some(stmt)) => statements.push(stmt),
            Ok(None) => {}
            Err(error) => {
                parser.record(error);
                parser.resume(start, Resume::Statement);
            }
        }
    }
    if parser.at_limit() {
        return Err(parser.errors.last().unwrap().clone());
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
