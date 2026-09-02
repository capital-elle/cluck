//! Parse bodies as sequences of statements.
//! Equates are not yet supported.

use crate::{lex::TokenStream, parser::ast::Body};

use super::{statement::parse_statement, ParseError};

/// Parse a body as a sequence of statements.
pub fn parse_body(ts: &mut TokenStream) -> Result<Body, ParseError> {
    let mut statements = vec![];
    while let Some(stmt) = parse_statement(ts)? {
        statements.push(stmt);
    }
    Ok(Body { statements })
}
