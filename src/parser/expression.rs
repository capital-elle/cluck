use super::{
    ast::{self, BinaryOp},
    map_ts_error,
    typespec::parse_typespec,
    ParseError,
};
use crate::lex::{Token, TokenStream};

/// Functionality related to parsing expressions.

pub fn parse_expression(
    ts: &mut TokenStream,
    min_precedence: usize,
) -> Result<ast::Expression, ParseError> {
    let mut lhs = parse_primary(ts)?.ok_or(ParseError::ParseFailed(
        "Failed to get a primary when expected".to_owned(),
    ))?;
    let mut next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
    while next.is_bin_op() && next.precedence() >= min_precedence {
        let token = ts.next().ok_or(ParseError::UnexpectedEOF)?;
        let op = BinaryOp::from_token(&token).ok_or(ParseError::UnhandledCase)?;

        let rhs = parse_expression(ts, token.precedence() + 1)?;
        lhs = ast::Expression::BinaryExp {
            op: op,
            left: Box::new(lhs),
            right: Box::new(rhs),
        };
        next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
    }
    Ok(lhs)
}

fn parse_primary(ts: &mut TokenStream) -> Result<Option<ast::Expression>, ParseError> {
    let next: Option<Token> = ts.peek();
    if next.is_none() {
        return Ok(None);
    }

    // This is a little messy, but we want to see if we start with a "Typsepec" followed by a '$'
    if let Some(cluster_call) = try_cluster_call(ts)? {
        return Ok(Some(ast::Expression::Primary(cluster_call)));
    }

    let next = next.unwrap();
    ts.next();
    let mut primary = match next {
        Token::Minus => {
            let arg = parse_primary(ts)?.ok_or(ParseError::UnhandledCase)?;
            let unary = ast::Expression::UnaryExp {
                op: ast::UnaryOp::Negate,
                exp: Box::new(arg),
            };
            Ok(Some(unary))
        }
        Token::Not => {
            let arg = parse_primary(ts)?.ok_or(ParseError::UnhandledCase)?;
            let unary = ast::Expression::UnaryExp {
                op: ast::UnaryOp::Not,
                exp: Box::new(arg),
            };
            Ok(Some(unary))
        }
        Token::IntegerLiteral(i) => Ok(Some(ast::Expression::Primary(ast::Primary::IntLiteral(i)))),
        Token::RealLiteral(r) => Ok(Some(ast::Expression::Primary(ast::Primary::RealLiteral(r)))),
        Token::CharLiteral(c) => Ok(Some(ast::Expression::Primary(ast::Primary::CharLiteral(c)))),
        Token::StringLiteral(s) => Ok(Some(ast::Expression::Primary(ast::Primary::StringLiteral(
            s,
        )))),
        Token::Nil => Ok(Some(ast::Expression::Primary(ast::Primary::Nil))),
        Token::True => Ok(Some(ast::Expression::Primary(ast::Primary::BoolLiteral(
            true,
        )))),
        Token::False => Ok(Some(ast::Expression::Primary(ast::Primary::BoolLiteral(
            false,
        )))),
        Token::LParen => {
            let exp = parse_expression(ts, 0)?;
            ts.expect_next(&Token::RParen).map_err(map_ts_error)?;
            Ok(Some(exp))
        }
        Token::Identifier(name) => {
            let id = ast::Primary::Identifier(name);
            Ok(Some(ast::Expression::Primary(id)))
        }
        _ => Err(ParseError::UnhandledCase),
    };
    if let Ok(Some(ast::Expression::Primary(ref p))) = primary.clone() {
        primary = handle_compound_primary(ts, p);
    }
    primary
}

fn handle_compound_primary(
    ts: &mut TokenStream,
    p: &ast::Primary,
) -> Result<Option<ast::Expression>, ParseError> {
    // TODO: This should repeat to see if we have a longer compound primary.
    if let Some(next) = ts.peek() {
        let compound = match next {
            Token::LParen => {
                ts.next();
                let mut args = vec![];
                loop {
                    let next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
                    if next == Token::RParen {
                        ts.next();
                        break;
                    }
                    let arg = parse_expression(ts, 0)?;
                    args.push(arg);
                    let next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
                    if next == Token::Comma {
                        ts.next();
                    }
                }
                Ok(Some(ast::Expression::Primary(ast::Primary::Invocation {
                    target: Box::new(p.clone()),
                    args: args,
                })))
            }
            _ => Ok(Some(ast::Expression::Primary(p.clone()))),
        };
        return compound;
    } else {
        todo!()
    };
}

fn try_cluster_call(ts: &mut TokenStream) -> Result<Option<ast::Primary>, ParseError> {
    ts.checkpoint();
    if let Ok(typespec) = parse_typespec(ts) {
        let maybe_dollar = ts.next();
        if maybe_dollar.is_none() || maybe_dollar.unwrap() != Token::Dollar {
            ts.rollback();
            return Ok(None);
        }
        let next = ts.next();
        match next {
            Some(Token::LBracket) => {
                // check for empty initializer
                if ts.is_next(&Token::RBracket) {
                    ts.next();
                    ts.commit();
                    return Ok(Some(ast::Primary::ArrayConstructor {
                        typ: typespec,
                        low_bound: None,
                        vals: vec![],
                    }));
                }
                // nomal case where there's an expression in the constructor.
                let mut vals = vec![];
                let first = parse_expression(ts, 0)?;
                let lower: Option<Box<ast::Expression>>;
                if !ts.eat_if(&Token::Colon) {
                    vals.push(first);
                    ts.eat_if(&Token::Comma);
                    lower = None;
                } else {
                    lower = Some(Box::new(first));
                }
                loop {
                    let next = ts.peek();
                    if next.is_none() {
                        return Err(ParseError::UnexpectedEOF);
                    }
                    if next.unwrap() == Token::RBracket {
                        ts.next();
                        break;
                    }
                    let val = parse_expression(ts, 0)?;
                    vals.push(val);
                    let got_comma = ts.eat_if(&Token::Comma);
                    if !got_comma && !ts.is_next(&Token::RBracket) {
                        return Err(ParseError::UnexpectedToken {
                            got: ts.next().unwrap(),
                            want: "comma or right bracket".to_owned(),
                        });
                    }
                }
                ts.commit();
                return Ok(Some(ast::Primary::ArrayConstructor {
                    typ: typespec,
                    low_bound: lower,
                    vals,
                }));
            }
            _ => {
                ts.rollback();
                return Ok(None);
            }
        }
    } else {
        ts.rollback();
    }
    Ok(None)
}
