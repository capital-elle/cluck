/// Handle bodies in the code -- a body is a sequence of statements prefixed by equatres
use crate::{
    lex::TokenStream,
    parser::ast::{Body, Statement},
};

use super::{statement::parse_statement, ParseError};

pub fn parse_body(ts: &mut TokenStream) -> Result<Body, ParseError> {
    let mut statements = vec![];
    while let Some(stmt) = parse_statement(ts)? {
        statements.push(stmt);
    }
    Ok(Body { statements })
}
