//! Parse routine bodies.

use crate::lex::{Token, TokenStream};

use super::{
    ast::{self, RoutineBody},
    equate::parse_equate_list,
    statement::parse_statement,
    ParseError,
};

/// This is the entry point to parse routine bodies - the core of a procedure or iterator.
/// routine_body = { equate }
///                { own_var }
///                { statement }
pub fn parse_routine_body(ts: &mut TokenStream) -> Result<ast::RoutineBody, ParseError> {
    let equates = parse_equate_list(ts)?;
    let mut own_vars = Vec::new();
    while ts.is_next(&Token::Own) {
        own_vars.push(parse_own_var(ts)?);
    }
    let mut statements = Vec::new();
    while !ts.is_empty() {
        if let Some(stmt) = parse_statement(ts)? {
            statements.push(stmt);
        } else {
            return Ok(RoutineBody {
                equates,
                own_vars,
                statements,
            });
        }
    }
    Err(ParseError::UnexpectedEOF.at(ts.current_span()))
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
    let declaration = parse_statement(ts)?.map(|statement| statement.node);
    match declaration {
        Some(
            node @ (ast::Statement::Decl { .. }
            | ast::Statement::InitializeVariable { .. }
            | ast::Statement::DeclInitInvocation { .. }),
        ) => Ok(ast::Spanned::new(node, span)),
        _ => Err(not_a_declaration()),
    }
}
