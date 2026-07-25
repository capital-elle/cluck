//! Functionality related to parsing expressions.

use super::{
    ast::{self, BinaryOp},
    typespec::parse_typespec,
    ParseError, SyntaxExpectation,
};
use crate::lex::{Token, TokenStream};

pub fn parse_expression(
    ts: &mut TokenStream,
    min_precedence: usize,
) -> Result<ast::SpannedExpression, ParseError> {
    let span = ts.current_span();
    parse_expression_inner(ts, min_precedence).map_err(|error| error.at(span))
}

fn parse_expression_inner(
    ts: &mut TokenStream,
    min_precedence: usize,
) -> Result<ast::SpannedExpression, ParseError> {
    let mut lhs = parse_primary(ts)?.ok_or(ParseError::ParseFailed(
        "Failed to get a primary when expected".to_owned(),
    ))?;
    loop {
        let should_continue = {
            let next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
            next.is_bin_op() && next.precedence() >= min_precedence
        };
        if !should_continue {
            break;
        }
        let operator_span = ts.current_span();
        let token = ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone();
        let op = BinaryOp::from_token(&token).ok_or(ParseError::UnhandledCase)?;

        let rhs = parse_expression(ts, token.precedence() + 1)?;
        let span = [lhs.span, operator_span, rhs.span]
            .into_iter()
            .flatten()
            .reduce(crate::lex::SourceSpan::cover);
        lhs = ast::Spanned::new(
            ast::Expression::BinaryExp {
                op,
                left: Box::new(lhs),
                right: Box::new(rhs),
            },
            span,
        );
    }
    Ok(lhs)
}

fn parse_primary(ts: &mut TokenStream) -> Result<Option<ast::SpannedExpression>, ParseError> {
    let span = ts.current_span();
    // This needs to be cloned rather than borrowed: `try_cluster_call` below takes `ts` by
    // `&mut` (it checkpoints/rolls back internally), and the match at the bottom of this
    // function consumes owned data (e.g. `Identifier(name)`) out of this token.
    let Some(next) = ts.peek().cloned() else {
        return Ok(None);
    };

    // This is a little messy, but we want to see if we start with a "Typsepec" followed by a '$'
    if let Some(cluster_call) = try_cluster_call(ts)? {
        return Ok(Some(ast::Spanned::new(
            ast::Expression::Primary(cluster_call),
            span,
        )));
    }

    ts.advance();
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
            ts.expect_next(&Token::RParen)?;
            return Ok(Some(exp));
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
    primary.map(|expression| expression.map(|node| ast::Spanned::new(node, span)))
}

fn handle_compound_primary(
    ts: &mut TokenStream,
    p: &ast::Primary,
) -> Result<Option<ast::Expression>, ParseError> {
    // TODO: This should repeat to see if we have a longer compound primary.
    if ts.is_next(&Token::LParen) {
        ts.advance();
        let mut args = vec![];
        loop {
            let next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
            if *next == Token::RParen {
                ts.advance();
                break;
            }
            let arg = parse_expression(ts, 0)?;
            args.push(arg);
            if ts.is_next(&Token::Comma) {
                ts.advance();
            }
        }
        Ok(Some(ast::Expression::Primary(ast::Primary::Invocation {
            target: Box::new(p.clone()),
            args,
        })))
    } else {
        Ok(Some(ast::Expression::Primary(p.clone())))
    }
}

fn try_cluster_call(ts: &mut TokenStream) -> Result<Option<ast::Primary>, ParseError> {
    ts.checkpoint();
    let result = try_cluster_call_inner(ts);
    match &result {
        // Successful parse, or a definitive non-match (wrong prefix): keep the consumed
        // tokens / rewind cleanly, no error to propagate past this point.
        Ok(Some(_)) => ts.commit(),
        Ok(None) => ts.rollback(),
        // A real parse error partway through an already-committed-to array constructor
        // (e.g. after consuming `$[`) must still roll back so the checkpoint stack stays
        // balanced for the caller, which will go on to try other primaries.
        Err(_) => ts.rollback(),
    }
    result
}

fn try_cluster_call_inner(ts: &mut TokenStream) -> Result<Option<ast::Primary>, ParseError> {
    let Ok(typespec) = parse_typespec(ts) else {
        return Ok(None);
    };
    if !ts.eat_if(&Token::Dollar) {
        return Ok(None);
    }
    if !ts.eat_if(&Token::LBracket) {
        return Ok(None);
    }
    // check for empty initializer
    if ts.is_next(&Token::RBracket) {
        ts.advance();
        return Ok(Some(ast::Primary::ArrayConstructor {
            typ: typespec,
            low_bound: None,
            vals: vec![],
        }));
    }
    // nomal case where there's an expression in the constructor.
    let mut vals = vec![];
    let first = parse_expression(ts, 0)?;
    let lower = if !ts.eat_if(&Token::Colon) {
        vals.push(first);
        ts.eat_if(&Token::Comma);
        None
    } else {
        Some(Box::new(first))
    };
    loop {
        let Some(next) = ts.peek() else {
            return Err(ParseError::UnexpectedEOF);
        };
        if *next == Token::RBracket {
            ts.advance();
            break;
        }
        let val = parse_expression(ts, 0)?;
        vals.push(val);
        let got_comma = ts.eat_if(&Token::Comma);
        if !got_comma && !ts.is_next(&Token::RBracket) {
            return Err(ParseError::UnexpectedSyntax {
                got: ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone(),
                want: SyntaxExpectation::CommaOrRightBracket,
            });
        }
    }
    Ok(Some(ast::Primary::ArrayConstructor {
        typ: typespec,
        low_bound: lower,
        vals,
    }))
}

#[cfg(test)]
mod tests {
    use super::parse_expression;
    use crate::lex::token::lex_src;
    use crate::lex::{SourceSpan, SpannedToken, TokenStream};
    use crate::parser::ast::Expression;

    #[test]
    fn binary_expression_spans_cover_their_own_operands() {
        let source = "1 + 2 * 3;";
        let expression_end = source.len() - 1;
        let tokens = lex_src(source)
            .spanned()
            .map(|(token, range)| SpannedToken {
                token: token.expect("source should lex"),
                span: SourceSpan::from_byte_range(source, range),
            })
            .collect();
        let mut token_stream = TokenStream::from_spanned(tokens);

        let expression = parse_expression(&mut token_stream, 0).expect("source should parse");
        assert_eq!(expression.span.expect("outer span").start.offset, 0);
        assert_eq!(
            expression.span.expect("outer span").end.offset,
            expression_end
        );

        let Expression::BinaryExp { right, .. } = expression.node else {
            panic!("expected outer binary expression");
        };
        assert_eq!(right.span.expect("right span").start.offset, 4);
        assert_eq!(right.span.expect("right span").end.offset, expression_end);
    }
}
