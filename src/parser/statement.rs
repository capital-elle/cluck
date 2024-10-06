use crate::lex::{Token, TokenStream};

use super::{ast, expression::parse_expression, map_ts_error, ParseError};

/// Functionality related to parsing statements.  This includes the various types of statements that
/// CLU supports.

pub fn parse_statement(ts: &mut TokenStream) -> Result<Option<ast::Statement>, ParseError> {
    let next = ts.peek();
    if next.is_none() {
        return Ok(None);
    }
    let next = next.unwrap();
    match next {
        Token::Return => {
            let mut exprs = vec![];
            ts.next();
            // if there is a return value it will be wrapped in parens.
            if ts.is_next(&Token::LParen) {
                ts.next();
                let expr = parse_expression(ts, 0)?;
                exprs.push(expr);
                ts.expect_next(&Token::RParen)
                    .map_err(|e| map_ts_error(e))?;
            }
            ts.skip_semi();
            Ok(Some(ast::Statement::Return(exprs)))
        }
        _ => {
            return Ok(None);
        }
    }
}
