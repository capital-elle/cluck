//! Parse bodies as a list of equates followed by a sequence of statements.

use crate::{lex::TokenStream, parser::ast::Body};

use super::{equate::parse_equate_list, statement::parse_statement, ParseError};

/// Parse a body as its equates followed by a sequence of statements.
pub fn parse_body(ts: &mut TokenStream) -> Result<Body, ParseError> {
    let equates = parse_equate_list(ts)?;
    let mut statements = vec![];
    while let Some(stmt) = parse_statement(ts)? {
        statements.push(stmt);
    }
    Ok(Body {
        equates,
        statements,
    })
}
