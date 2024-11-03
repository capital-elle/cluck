use std::vec;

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
            let next = ts.peek();
            if next.is_none() {
                return Ok(id_expr);
            }

            ts.skip_semi();
            Ok(id_expr)
        }
        Token::If => {
            ts.next();
            let condition = parse_expression(ts, 0)?;
            ts.expect_next(&Token::Then).map_err(map_ts_error)?;
            let then_body = super::body::parse_body(ts)?;
            let mut else_body = None;
            let mut elseif_branches = vec![];
            while ts.is_next(&Token::ElseIf) {
                ts.next();
                let condition = parse_expression(ts, 0)?;
                ts.expect_next(&Token::Then).map_err(map_ts_error)?;
                let body = super::body::parse_body(ts)?;
                elseif_branches.push((condition, body));
            }
            if ts.is_next(&Token::Else) {
                ts.next();
                else_body = Some(super::body::parse_body(ts)?);
            }
            let if_stmt = build_if_statement(condition, then_body, elseif_branches, else_body)?;
            ts.expect_next(&Token::End).map_err(map_ts_error)?;
            ts.skip_semi();
            Ok(Some(if_stmt))
        }
        _ => {
            return Ok(None);
        }
    }
}

fn build_if_statement(
    condition: ast::Expression,
    then_body: ast::Body,
    elseif_branches: Vec<(ast::Expression, ast::Body)>,
    else_body: Option<ast::Body>,
) -> Result<ast::Statement, ParseError> {
    // we need to build the if statement in reverse order, so we will start with the else branch
    let mut else_stmt = else_body;
    for (elseif_condition, elseif_body) in elseif_branches.into_iter().rev() {
        let if_stmt = ast::Statement::If {
            condition: elseif_condition,
            then: elseif_body,
            else_: else_stmt,
        };
        else_stmt = Some(ast::Body {
            statements: vec![if_stmt],
        });
    }
    Ok(ast::Statement::If {
        condition: condition,
        then: then_body,
        else_: else_stmt,
    })
}

fn process_identifier(
    ts: &mut TokenStream,
    name: String,
) -> Result<Option<ast::Statement>, ParseError> {
    let mut next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
    match next {
        Token::Colon => {
            ts.next(); // consume the colon

            // this is either idn: type_spec := expresson or a decl
            let type_spec = parse_typespec(ts)?;
            if !ts.is_next(&Token::Assign) {
                return Ok(Some(ast::Statement::Decl {
                    vars: vec![name],
                    typ: type_spec,
                }));
            }

            ts.expect_next(&Token::Assign).map_err(map_ts_error)?;

            let expression = parse_expression(ts, 0);
            Ok(Some(ast::Statement::InitializeVariable {
                name: name,
                typ: type_spec,
                exp: expression.unwrap(),
            }))
        }
        Token::Comma => {
            let mut vars = vec![name];
            while next == Token::Comma {
                ts.next(); // consume the comma
                next = ts.next().ok_or(ParseError::UnexpectedEOF)?;
                if let Token::Identifier(name) = next {
                    vars.push(name);
                } else {
                    return Err(ParseError::ParseFailed(
                        "Failed to parse statement with identifier".to_owned(),
                    ));
                }
                next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
            }

            if next != Token::Colon {
                return Err(ParseError::UnexpectedToken {
                    got: next,
                    want: Token::Colon.to_string(),
                });
            }
            ts.next(); // consume the colon
            let type_spec = parse_typespec(ts)?;
            Ok(Some(ast::Statement::Decl {
                vars: vars,
                typ: type_spec,
            }))
        }
        Token::Assign => {
            ts.next(); // consume the assign
            let expression = parse_expression(ts, 0)?;
            ts.skip_semi();
            Ok(Some(ast::Statement::Assign {
                name: name,
                exp: expression,
            }))
        }
        Token::LParen => {
            ts.next(); // consume the lparen

            let mut args = vec![];
            while !ts.is_next(&Token::RParen) {
                let arg = parse_expression(ts, 0)?;
                args.push(arg);
                if ts.is_next(&Token::Comma) {
                    ts.next();
                }
            }
            ts.expect_next(&Token::RParen).map_err(map_ts_error)?;
            ts.skip_semi();
            Ok(Some(ast::Statement::Invocation {
                target: ast::Primary::Identifier(name),
                args: args,
            }))
        }
        _ => Err(ParseError::ParseFailed(
            "Failed to parse statement with identifier".to_owned(),
        )),
    }
}
