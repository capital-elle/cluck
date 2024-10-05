use crate::lex::{Token, TokenStream};

use super::{ast, ParseError};

/// Functionality related to parsing expressions.

pub fn parse_expression(ts: &mut TokenStream) -> Result<ast::Expression, ParseError> {
    if let Some(primary) = parse_primary(ts)? {
        Ok(ast::Expression::Primary(primary))
    } else {
        Err(ParseError::UnhandledCase)
    }
}

fn parse_primary(ts: &mut TokenStream) -> Result<Option<ast::Primary>, ParseError> {
    let next = ts.peek();
    if next.is_none() {
        return Ok(None);
    }
    let next = next.unwrap();
    match next {
        Token::IntegerLiteral(i) => {
            ts.next();
            Ok(Some(ast::Primary::IntLiteral(i)))
        }
        _ => Err(ParseError::UnhandledCase),
    }
}
