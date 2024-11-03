use super::{
    ast::{self, BinaryOp},
    map_ts_error, ParseError,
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
