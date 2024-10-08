use crate::lex::{Token, TokenStream};

use super::{
    ast, expression::parse_expression, map_ts_error, typespec::parse_typespec, ParseError,
};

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
        Token::Identifier(name) => {
            ts.next(); // consume the identifier
            let id_expr = process_identifier(ts, name.clone())?;
            if id_expr.is_none() {
                return Ok(None);
            }
            ts.skip_semi();
            Ok(id_expr)
        }
        _ => {
            return Ok(None);
        }
    }
}

fn process_identifier(
    ts: &mut TokenStream,
    name: String,
) -> Result<Option<ast::Statement>, ParseError> {
    let next = ts.peek();
    if next.is_none() {
        return Ok(None);
    }
    let next = ts.next().unwrap();
    match next {
        Token::Colon => {
            // this is either idn: type_spec := expresson or decl, ... := invocation.
            // at this phase we will only handle the first case.
            let type_spec = parse_typespec(ts)?;
            ts.expect_next(&Token::Assign).map_err(map_ts_error)?;
            let expression = parse_expression(ts, 0)?;
            Ok(Some(ast::Statement::InitializeVariable {
                name: name,
                typ: type_spec,
                exp: expression,
            }))
        }
        _ => Err(ParseError::ParseFailed(
            "Failed to parse statement with identifier".to_owned(),
        )),
    }
}
