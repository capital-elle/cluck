//! Functionality related to parsing expressions.

use super::{
    ast::{self, BinaryOp},
    typespec::parse_typespec,
    ParseError, SyntaxExpectation,
};
use crate::lex::{token::Precedence, Token, TokenStream};

/// Parse an expression from the token stream using precedence climbing.
pub fn parse_expression(ts: &mut TokenStream) -> Result<ast::SpannedExpression, ParseError> {
    parse_expression_with_precedence(ts, Precedence::Minimum)
}

/// Parse an expression with a minimum operator precedence, used for precedence climbing.
fn parse_expression_with_precedence(
    ts: &mut TokenStream,
    min_precedence: Precedence,
) -> Result<ast::SpannedExpression, ParseError> {
    let span = ts.current_span();
    parse_expression_inner(ts, min_precedence).map_err(|error| error.at(span))
}

/// Parse an expression using precedence climbing, without initial span tracking.
fn parse_expression_inner(
    ts: &mut TokenStream,
    min_precedence: Precedence,
) -> Result<ast::SpannedExpression, ParseError> {
    let mut lhs = parse_primary(ts)?;
    loop {
        let should_continue = {
            let next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
            next.precedence()
                .is_some_and(|precedence| precedence >= min_precedence)
        };
        if !should_continue {
            break;
        }
        let operator_span = ts.current_span();
        let token = ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone();
        let op = BinaryOp::from_token(&token).ok_or(ParseError::UnhandledCase)?;

        let precedence = token.precedence().ok_or(ParseError::UnhandledCase)?;
        // Operators of equal precedence group left to right, except `**`, which groups right to
        // left (CLU manual §10.9). Parsing its right operand at the same level lets that operand
        // absorb a following `**`, so `a ** b ** c` is `a ** (b ** c)`.
        let rhs_precedence = if precedence == Precedence::Power {
            precedence
        } else {
            precedence.tighter()
        };
        let rhs = parse_expression_with_precedence(ts, rhs_precedence)?;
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

/// Parse a primary expression: literals, identifiers, parenthesized expressions, and unary operators.
fn parse_primary(ts: &mut TokenStream) -> Result<ast::SpannedExpression, ParseError> {
    let span = ts.current_span();

    // This is a little messy, but we want to see if we start with a "Typsepec" followed by a '$'
    if let Some(cluster_call) = try_cluster_call(ts)? {
        let (primary, suffix_span) = parse_call_suffixes(ts, cluster_call)?;
        let span = [span, suffix_span]
            .into_iter()
            .flatten()
            .reduce(crate::lex::SourceSpan::cover);
        return Ok(ast::Spanned::new(ast::Expression::Primary(primary), span));
    }

    let next = ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone();
    let expression = match next {
        Token::Minus => {
            let arg = parse_primary(ts)?;
            let span = [span, arg.span]
                .into_iter()
                .flatten()
                .reduce(crate::lex::SourceSpan::cover);
            return Ok(ast::Spanned::new(
                ast::Expression::UnaryExp {
                    op: ast::UnaryOp::Negate,
                    exp: Box::new(arg),
                },
                span,
            ));
        }
        Token::Not => {
            let arg = parse_primary(ts)?;
            let span = [span, arg.span]
                .into_iter()
                .flatten()
                .reduce(crate::lex::SourceSpan::cover);
            return Ok(ast::Spanned::new(
                ast::Expression::UnaryExp {
                    op: ast::UnaryOp::Not,
                    exp: Box::new(arg),
                },
                span,
            ));
        }
        Token::IntegerLiteral(i) => ast::Expression::Primary(ast::Primary::IntLiteral(i)),
        Token::RealLiteral(r) => ast::Expression::Primary(ast::Primary::RealLiteral(r)),
        Token::CharLiteral(c) => ast::Expression::Primary(ast::Primary::CharLiteral(c)),
        Token::StringLiteral(s) => ast::Expression::Primary(ast::Primary::StringLiteral(s)),
        Token::Nil => ast::Expression::Primary(ast::Primary::Nil),
        Token::True => ast::Expression::Primary(ast::Primary::BoolLiteral(true)),
        Token::False => ast::Expression::Primary(ast::Primary::BoolLiteral(false)),
        Token::LParen => {
            let exp = parse_expression(ts)?;
            ts.expect_next(&Token::RParen)?;
            return Ok(exp);
        }
        Token::Identifier(name) => ast::Expression::Primary(ast::Primary::Identifier(name)),
        _ => return Err(ParseError::UnhandledCase),
    };

    let ast::Expression::Primary(primary) = expression else {
        return Err(ParseError::UnhandledCase);
    };
    let (primary, suffix_span) = parse_call_suffixes(ts, primary)?;
    let span = [span, suffix_span]
        .into_iter()
        .flatten()
        .reduce(crate::lex::SourceSpan::cover);
    Ok(ast::Spanned::new(ast::Expression::Primary(primary), span))
}

/// Parse zero or more function call suffixes `(args)` following a primary expression.
pub(super) fn parse_call_suffixes(
    ts: &mut TokenStream,
    mut primary: ast::Primary,
) -> Result<(ast::Primary, Option<crate::lex::SourceSpan>), ParseError> {
    let mut suffix_span = None;
    while ts.eat_if(&Token::LParen) {
        let mut args = vec![];
        loop {
            let next = ts.peek().ok_or(ParseError::UnexpectedEOF)?;
            if *next == Token::RParen {
                suffix_span = ts.current_span();
                ts.advance();
                break;
            }
            let arg = parse_expression(ts)?;
            args.push(arg);
            let got_comma = ts.eat_if(&Token::Comma);
            if !got_comma && !ts.is_next(&Token::RParen) {
                return Err(ParseError::UnexpectedSyntax {
                    got: ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone(),
                    want: SyntaxExpectation::CommaOrRightParen,
                });
            }
        }
        primary = ast::Primary::Invocation {
            target: Box::new(primary),
            args,
        };
    }
    Ok((primary, suffix_span))
}

/// Attempt to parse an array constructor, rolling back on failure.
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

/// Parse an array constructor of the form `TypeSpec$[elements]`.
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
    // Normal case where there's an expression in the constructor.
    let mut vals = vec![];
    let first = parse_expression(ts)?;
    let lower = if !ts.eat_if(&Token::Colon) {
        vals.push(first);
        let got_comma = ts.eat_if(&Token::Comma);
        if !got_comma && !ts.is_next(&Token::RBracket) {
            return Err(ParseError::UnexpectedSyntax {
                got: ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone(),
                want: SyntaxExpectation::CommaOrRightBracket,
            });
        }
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
        let val = parse_expression(ts)?;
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
    use crate::parser::ast::{Expression, Primary};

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

        let expression = parse_expression(&mut token_stream).expect("source should parse");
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

    #[test]
    fn compound_primary_calls_can_chain() {
        let source = "factory(1)(2,3);";
        let expression_end = source.len() - 1;
        let tokens = lex_src(source)
            .spanned()
            .map(|(token, range)| SpannedToken {
                token: token.expect("source should lex"),
                span: SourceSpan::from_byte_range(source, range),
            })
            .collect();
        let expression =
            parse_expression(&mut TokenStream::from_spanned(tokens)).expect("source should parse");

        assert_eq!(expression.span.expect("call span").start.offset, 0);
        assert_eq!(
            expression.span.expect("call span").end.offset,
            expression_end
        );

        let Expression::Primary(Primary::Invocation { target, args }) = expression.node else {
            panic!("expected outer invocation");
        };
        assert_eq!(args.len(), 2);

        let Primary::Invocation { target, args } = *target else {
            panic!("expected inner invocation");
        };
        assert_eq!(args.len(), 1);
        assert!(matches!(*target, Primary::Identifier(ref name) if name == "factory"));
    }
}
