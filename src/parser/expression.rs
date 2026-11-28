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
    while let Some(precedence) = ts
        .peek()
        .and_then(Token::precedence)
        .filter(|precedence| *precedence >= min_precedence)
    {
        let operator_span = ts.current_span();
        let token = ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone();
        let op = BinaryOp::from_token(&token).ok_or(ParseError::UnhandledCase)?;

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

    if let Some((primary, suffix_span)) = parse_type_primary(ts)? {
        let span = [span, suffix_span]
            .into_iter()
            .flatten()
            .reduce(crate::lex::SourceSpan::cover);
        return Ok(ast::Spanned::new(ast::Expression::Primary(primary), span));
    }

    let next = ts
        .advance()
        .ok_or_else(|| ParseError::UnexpectedEOF.at(span))?
        .clone();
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
        got => {
            return Err(ParseError::UnexpectedSyntax {
                got,
                want: SyntaxExpectation::Expression,
            }
            .at(span))
        }
    };

    let ast::Expression::Primary(primary) = expression else {
        return Err(ParseError::UnhandledCase);
    };
    let (primary, suffix_span) = parse_suffixes(ts, primary)?;
    let span = [span, suffix_span]
        .into_iter()
        .flatten()
        .reduce(crate::lex::SourceSpan::cover);
    Ok(ast::Spanned::new(ast::Expression::Primary(primary), span))
}

/// Parse a primary that starts with `TypeSpec$`, and any suffixes after it. Returns `None`,
/// consuming nothing, if the tokens don't start that way.
pub(super) fn parse_type_primary(
    ts: &mut TokenStream,
) -> Result<Option<(ast::Primary, Option<crate::lex::SourceSpan>)>, ParseError> {
    let Some(primary) = try_cluster_call(ts)? else {
        return Ok(None);
    };
    let end = ts.previous_span();
    let (primary, suffix_span) = parse_suffixes(ts, primary)?;
    Ok(Some((primary, suffix_span.or(end))))
}

/// Parse call and element selection suffixes on a primary.
pub(super) fn parse_suffixes(
    ts: &mut TokenStream,
    mut primary: ast::Primary,
) -> Result<(ast::Primary, Option<crate::lex::SourceSpan>), ParseError> {
    let mut suffix_span = None;
    loop {
        primary = if ts.eat_if(&Token::LParen) {
            let mut args = vec![];
            if !ts.is_next(&Token::RParen) {
                args.push(parse_expression(ts)?);
            }
            finish_expression_list(
                ts,
                &mut args,
                &Token::RParen,
                SyntaxExpectation::CommaOrRightParen,
            )?;
            ast::Primary::Invocation {
                target: Box::new(primary),
                args,
            }
        } else if ts.eat_if(&Token::LBracket) {
            let index = parse_expression(ts)?;
            ts.expect_next(&Token::RBracket)?;
            ast::Primary::Index {
                target: Box::new(primary),
                index: Box::new(index),
            }
        } else {
            break;
        };
        suffix_span = ts.previous_span();
    }
    Ok((primary, suffix_span))
}

/// Attempt to parse a form that starts with `TypeSpec$`, rolling back on failure.
fn try_cluster_call(ts: &mut TokenStream) -> Result<Option<ast::Primary>, ParseError> {
    ts.checkpoint();
    let result = try_cluster_call_inner(ts);
    match &result {
        // Successful parse, or a definitive non-match (wrong prefix): keep the consumed
        // tokens / rewind cleanly, no error to propagate past this point.
        Ok(Some(_)) => ts.commit(),
        Ok(None) => ts.rollback(),
        // A real parse error partway through an already-committed-to `T$` form (e.g. after
        // consuming `$[`) still pops the checkpoint, so that the stack stays balanced for any
        // caller that has checkpoints of its own.
        Err(_) => ts.rollback(),
    }
    result
}

/// Parse `TypeSpec$` followed by an array constructor's `[elements]` or an operation's name.
fn try_cluster_call_inner(ts: &mut TokenStream) -> Result<Option<ast::Primary>, ParseError> {
    let Ok(typespec) = parse_typespec(ts) else {
        return Ok(None);
    };
    if !ts.eat_if(&Token::Dollar) {
        return Ok(None);
    }
    match ts.peek().cloned() {
        Some(Token::LBracket) => {
            ts.advance();
            parse_array_constructor(ts, typespec).map(Some)
        }
        Some(Token::Identifier(name)) => {
            ts.advance();
            Ok(Some(ast::Primary::TypeOperation {
                typ: typespec,
                name,
                parameters: parse_constant_parameters(ts)?,
            }))
        }
        _ => Err(unexpected_syntax(
            ts,
            SyntaxExpectation::OperationNameOrLeftBracket,
        )),
    }
}

/// Consume the next token and report that it isn't what `want` describes, at the token's own
/// location rather than at the start of the enclosing expression.
fn unexpected_syntax(ts: &mut TokenStream, want: SyntaxExpectation) -> ParseError {
    let span = ts.current_span();
    match ts.advance() {
        Some(got) => ParseError::UnexpectedSyntax {
            got: got.clone(),
            want,
        }
        .at(span),
        None => ParseError::UnexpectedEOF.at(span),
    }
}

/// Parse the rest of an array constructor after `TypeSpec$[`.
fn parse_array_constructor(
    ts: &mut TokenStream,
    typespec: ast::TypeSpec,
) -> Result<ast::Primary, ParseError> {
    let mut vals = vec![];
    let mut low_bound = None;
    if !ts.is_next(&Token::RBracket) {
        let first = parse_expression(ts)?;
        if ts.eat_if(&Token::Colon) {
            low_bound = Some(Box::new(first));
            if !ts.is_next(&Token::RBracket) {
                vals.push(parse_expression(ts)?);
            }
        } else {
            vals.push(first);
        }
    }
    finish_expression_list(
        ts,
        &mut vals,
        &Token::RBracket,
        SyntaxExpectation::CommaOrRightBracket,
    )?;
    Ok(ast::Primary::ArrayConstructor {
        typ: typespec,
        low_bound,
        vals,
    })
}

/// Parse any comma-separated expressions after the first item, then consume the closing token.
fn finish_expression_list(
    ts: &mut TokenStream,
    items: &mut Vec<ast::SpannedExpression>,
    closing: &Token,
    separator_or_closing: SyntaxExpectation,
) -> Result<(), ParseError> {
    while ts.eat_if(&Token::Comma) {
        if ts.is_next(closing) || ts.is_next(&Token::Comma) {
            return Err(unexpected_syntax(ts, SyntaxExpectation::Expression));
        }
        items.push(parse_expression(ts)?);
    }
    if !ts.eat_if(closing) {
        return Err(unexpected_syntax(ts, separator_or_closing));
    }
    Ok(())
}

/// Parse an operation name's optional `[constant, ...]` suffix.
fn parse_constant_parameters(ts: &mut TokenStream) -> Result<Vec<ast::Constant>, ParseError> {
    let mut parameters = vec![];
    if !ts.eat_if(&Token::LBracket) {
        return Ok(parameters);
    }
    loop {
        if matches!(ts.peek(), Some(Token::RBracket | Token::Comma)) {
            return Err(unexpected_syntax(ts, SyntaxExpectation::Constant));
        }
        parameters.push(parse_constant(ts)?);
        if ts.eat_if(&Token::RBracket) {
            return Ok(parameters);
        }
        if !ts.eat_if(&Token::Comma) {
            return Err(unexpected_syntax(
                ts,
                SyntaxExpectation::CommaOrRightBracket,
            ));
        }
    }
}

/// Parse a constant, which is a type spec or an expression. The only expressions that start with a
/// type spec are `TypeSpec$` forms such as `array[int]$create(1)`. A lone identifier could name
/// either a type or a constant, so it's left for semantic analysis to resolve. A parenthesized
/// name can only be an expression.
pub(super) fn parse_constant(ts: &mut TokenStream) -> Result<ast::Constant, ParseError> {
    let starts_with_type_keyword = matches!(
        ts.peek(),
        Some(
            Token::Null
                | Token::Bool
                | Token::Int
                | Token::Real
                | Token::Char
                | Token::String
                | Token::Array
        )
    );
    ts.checkpoint();
    match parse_typespec(ts) {
        Ok(typ) if !ts.is_next(&Token::Dollar) && !matches!(typ, ast::TypeSpec::Named(_)) => {
            ts.commit();
            return Ok(ast::Constant::Type(typ));
        }
        // An expression can only start with a type keyword once its type spec is complete, so
        // the type spec's error is the precise one.
        Err(error) if starts_with_type_keyword => {
            ts.rollback();
            return Err(error);
        }
        _ => {}
    }
    ts.rollback();
    let starts_with_identifier = matches!(ts.peek(), Some(Token::Identifier(_)));
    let exp = parse_expression(ts)?;
    Ok(match exp.node {
        ast::Expression::Primary(ast::Primary::Identifier(name)) if starts_with_identifier => {
            ast::Constant::Name(ast::Spanned::new(name, exp.span))
        }
        _ => ast::Constant::Expression(exp),
    })
}

#[cfg(test)]
mod tests {
    use super::parse_expression;
    use crate::lex::token::lex_src;
    use crate::lex::{SourceSpan, SpannedToken, TokenStream};
    use crate::parser::ast::{Expression, Primary};
    use crate::parser::ParseError;

    fn spanned_stream(source: &str) -> TokenStream {
        let tokens = lex_src(source)
            .spanned()
            .map(|(token, range)| SpannedToken {
                token: token.expect("source should lex"),
                span: SourceSpan::from_byte_range(source, range),
            })
            .collect();
        TokenStream::from_spanned(tokens)
    }

    /// The byte range that a parse error of `source` is reported at.
    fn error_range(source: &str) -> (usize, usize) {
        match parse_expression(&mut spanned_stream(source)).expect_err("source should not parse") {
            ParseError::Located { span, .. } => (span.start.offset, span.end.offset),
            error => panic!("expected a located error, got {error:?}"),
        }
    }

    #[test]
    fn type_operation_errors_point_at_the_offending_token() {
        assert_eq!(error_range("int$(1, 2);"), (4, 5));
        assert_eq!(error_range("int$op[int bool](1);"), (11, 15));
        assert_eq!(error_range("int$op[array int](1);"), (13, 16));
    }

    #[test]
    fn expression_list_errors_point_at_the_offending_token() {
        assert_eq!(error_range("f(1,);"), (4, 5));
        assert_eq!(error_range("f(1 22);"), (4, 6));
        assert_eq!(error_range("array[int]$[1,];"), (14, 15));
        assert_eq!(error_range("array[int]$[1 22];"), (14, 16));
        assert_eq!(error_range("array[int]$[3: 1 22];"), (17, 19));
    }

    #[test]
    fn missing_operation_constants_point_at_the_closing_bracket() {
        assert_eq!(error_range("int$op[];"), (7, 8));
        assert_eq!(error_range("int$op[int,];"), (11, 12));
    }

    #[test]
    fn index_errors_point_at_the_offending_token_or_eof() {
        assert_eq!(error_range("xs[]"), (3, 4));
        assert_eq!(error_range("xs[1, 2]"), (4, 5));
        assert_eq!(error_range("xs[1"), (4, 4));
    }

    #[test]
    fn index_span_ends_at_its_closing_bracket() {
        let source = "f(x)[2];";
        let expression =
            parse_expression(&mut spanned_stream(source)).expect("source should parse");
        let span = expression.span.expect("index span");
        assert_eq!((span.start.offset, span.end.offset), (0, source.len() - 1));
    }

    #[test]
    fn bare_type_operation_span_covers_its_parameters() {
        let source = "int$op[int, 3];";
        let expression =
            parse_expression(&mut spanned_stream(source)).expect("source should parse");
        let span = expression.span.expect("reference span");
        assert_eq!((span.start.offset, span.end.offset), (0, source.len() - 1));
    }

    #[test]
    fn invoked_type_operation_span_ends_at_its_closing_paren() {
        let source = "array[int]$create(5);";
        let expression =
            parse_expression(&mut spanned_stream(source)).expect("source should parse");
        let span = expression.span.expect("call span");
        assert_eq!((span.start.offset, span.end.offset), (0, source.len() - 1));
    }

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
