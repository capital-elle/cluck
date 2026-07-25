//! Parse routine bodies.

use crate::lex::TokenStream;

use super::{
    ast::{self, RoutineBody},
    statement::parse_statement,
    ParseError,
};

/// This is the entry point to parse routine bodies - the core of a procedure or iterator.
/// routine_body = { equate }
///                { own_var }
///                { statement }
/// Equates and own variables are not yet parsed.
pub fn parse_routine_body(ts: &mut TokenStream) -> Result<ast::RoutineBody, ParseError> {
    let mut statements = Vec::new();
    while !ts.is_empty() {
        if let Some(stmt) = parse_statement(ts)? {
            statements.push(stmt);
        } else {
            return Ok(RoutineBody { statements });
        }
    }
    Err(ParseError::UnexpectedEOF)
}
