//! Functionality related to parsing expressions.

use super::{
    ast::{self, BinaryOp},
    cover, finish_comma_list, parse_comma_list, parse_optional_comma_list,
    typespec::{is_type_keyword, parse_field_names, parse_identifier, parse_typespec},
    unexpected_syntax, ListDelimiter, ParseError, SyntaxExpectation,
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
    let mut lhs = parse_operand(ts)?;
    while let Some((op, precedence)) = peek_operator(ts, min_precedence) {
        let operator_span = ts.current_span();
        ts.advance();

        // Operators of equal precedence group left to right, except `**`, which groups right to
        // left (CLU manual §10.9). Parsing its right operand at the same level lets that operand
        // absorb a following `**`, so `a ** b ** c` is `a ** (b ** c)`.
        let rhs_precedence = if precedence == Precedence::Power {
            precedence
        } else {
            precedence.tighter()
        };
        let rhs = parse_expression_with_precedence(ts, rhs_precedence)?;
        let span = cover([lhs.span, operator_span, rhs.span]);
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

fn peek_operator(ts: &TokenStream, min_precedence: Precedence) -> Option<(BinaryOp, Precedence)> {
    let op = BinaryOp::from_token(ts.peek()?)?;
    let precedence = op.precedence();
    (precedence >= min_precedence).then_some((op, precedence))
}

/// Parse an operand, including unary operators and parenthesized expressions.
fn parse_operand(ts: &mut TokenStream) -> Result<ast::SpannedExpression, ParseError> {
    let span = ts.current_span();

    if let Some(primary) = try_parse_primary(ts)? {
        return Ok(ast::Spanned::new(
            ast::Expression::Primary(primary.node),
            primary.span,
        ));
    }

    if ts.eat_if(&Token::LParen) {
        let exp = parse_expression(ts)?;
        ts.expect_next(&Token::RParen)?;
        return Ok(exp);
    }

    let op = match ts.peek() {
        Some(Token::Minus) => ast::UnaryOp::Negate,
        Some(Token::Not) => ast::UnaryOp::Not,
        _ => return Err(unexpected_syntax(ts, SyntaxExpectation::Expression)),
    };
    ts.advance();
    let exp = parse_operand(ts)?;
    let span = cover([span, exp.span]);
    Ok(ast::Spanned::new(
        ast::Expression::UnaryExp {
            op,
            exp: Box::new(exp),
        },
        span,
    ))
}

/// Parse a primary and all of its suffixes. Leave the stream untouched if no primary starts here.
pub(super) fn try_parse_primary(
    ts: &mut TokenStream,
) -> Result<Option<ast::Spanned<ast::Primary>>, ParseError> {
    let span = ts.current_span();
    let primary = if let Some(primary) = try_parse_type_primary(ts)? {
        primary
    } else if ts.eat_if(&Token::Up) {
        ast::Primary::Up(parse_conversion_operand(ts)?)
    } else if ts.eat_if(&Token::Down) {
        ast::Primary::Down(parse_conversion_operand(ts)?)
    } else {
        let primary = match ts.peek() {
            Some(Token::IntegerLiteral(i)) => ast::Primary::IntLiteral(*i),
            Some(Token::RealLiteral(r)) => ast::Primary::RealLiteral(*r),
            Some(Token::CharLiteral(c)) => ast::Primary::CharLiteral(*c),
            Some(Token::StringLiteral(s)) => ast::Primary::StringLiteral(s.clone()),
            Some(Token::Nil) => ast::Primary::Nil,
            Some(Token::True) => ast::Primary::BoolLiteral(true),
            Some(Token::False) => ast::Primary::BoolLiteral(false),
            Some(Token::Identifier(name)) => ast::Primary::Identifier(name.clone()),
            _ => return Ok(None),
        };
        ts.advance();
        primary
    };
    let primary = parse_suffixes(ts, primary)?;
    let span = cover([span, ts.previous_span()]);
    Ok(Some(ast::Spanned::new(primary, span)))
}

/// Parse the parenthesized operand of `up` or `down`.
fn parse_conversion_operand(
    ts: &mut TokenStream,
) -> Result<Box<ast::SpannedExpression>, ParseError> {
    ts.expect_next(&Token::LParen)?;
    let operand = parse_expression(ts)?;
    ts.expect_next(&Token::RParen)?;
    Ok(Box::new(operand))
}

/// Parse call, element selection, and component selection suffixes on a primary.
fn parse_suffixes(
    ts: &mut TokenStream,
    mut primary: ast::Primary,
) -> Result<ast::Primary, ParseError> {
    loop {
        primary = if ts.eat_if(&Token::LParen) {
            let args = parse_optional_comma_list(ts, ListDelimiter::Paren, parse_expression)?;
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
        } else if ts.eat_if(&Token::Dot) {
            let name = parse_identifier(ts)?;
            ast::Primary::FieldSelection {
                target: Box::new(primary),
                name,
            }
        } else {
            break;
        };
    }
    Ok(primary)
}

/// Parse `TypeSpec$` followed by a constructor (`[elements]` or `{fields}`) or an operation name.
/// Leaves the stream untouched when returning `Ok(None)` or `Err(_)`.
fn try_parse_type_primary(ts: &mut TokenStream) -> Result<Option<ast::Primary>, ParseError> {
    ts.attempt(|ts| {
        if !ts.peek().is_some_and(is_type_keyword)
            && !matches!(ts.peek(), Some(Token::Identifier(_)))
        {
            return Ok(None);
        }
        let typespec = parse_typespec(ts)?;
        if !ts.eat_if(&Token::Dollar) {
            let ast::TypeSpec::Instance(name, mut actuals) = typespec else {
                return Ok(None);
            };
            // A single expression can still be an index. Name resolution decides.
            if actuals.len() != 1 || matches!(actuals[0].node, ast::Constant::Type(_)) {
                return Ok(Some(ast::Primary::Instance(name, actuals)));
            }
            let index = match actuals.remove(0).node {
                ast::Constant::Name(id) => ast::Spanned::new(
                    ast::Expression::Primary(ast::Primary::Identifier(id.node)),
                    id.span,
                ),
                ast::Constant::Expression(exp) => exp,
                ast::Constant::Type(_) => unreachable!(),
            };
            return Ok(Some(ast::Primary::Index {
                target: Box::new(ast::Primary::Identifier(name)),
                index: Box::new(index),
            }));
        }
        match ts.peek().cloned() {
            Some(Token::LBracket) => {
                ts.advance();
                parse_array_constructor(ts, typespec).map(Some)
            }
            Some(Token::LBrace) => {
                ts.advance();
                parse_field_constructor(ts, typespec).map(Some)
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
                SyntaxExpectation::OperationNameOrConstructor,
            )),
        }
    })
}

/// Parse the rest of a record or struct constructor after `TypeSpec${`: `field, ... }`.
fn parse_field_constructor(
    ts: &mut TokenStream,
    typespec: ast::TypeSpec,
) -> Result<ast::Primary, ParseError> {
    let fields = parse_comma_list(ts, ListDelimiter::Brace, parse_field_init)?;
    Ok(ast::Primary::FieldConstructor {
        typ: typespec,
        fields,
    })
}

fn parse_field_init(ts: &mut TokenStream) -> Result<ast::FieldInit, ParseError> {
    let names = parse_field_names(ts)?;
    let value = parse_expression(ts)?;
    Ok(ast::FieldInit { names, value })
}

/// Parse the rest of an array constructor after `TypeSpec$[`: `[low:] [expr, ...] ]`.
fn parse_array_constructor(
    ts: &mut TokenStream,
    typespec: ast::TypeSpec,
) -> Result<ast::Primary, ParseError> {
    if ts.eat_if(&Token::RBracket) {
        return Ok(ast::Primary::ArrayConstructor {
            typ: typespec,
            low_bound: None,
            vals: vec![],
        });
    }

    let first = parse_expression(ts)?;
    let (low_bound, vals) = if ts.eat_if(&Token::Colon) {
        let vals = parse_optional_comma_list(ts, ListDelimiter::Bracket, parse_expression)?;
        (Some(Box::new(first)), vals)
    } else {
        let vals = finish_comma_list(ts, first, ListDelimiter::Bracket, parse_expression)?;
        (None, vals)
    };

    Ok(ast::Primary::ArrayConstructor {
        typ: typespec,
        low_bound,
        vals,
    })
}

/// Parse an operation name's optional `[constant, ...]` suffix.
fn parse_constant_parameters(ts: &mut TokenStream) -> Result<Vec<ast::Constant>, ParseError> {
    if !ts.eat_if(&Token::LBracket) {
        return Ok(vec![]);
    }
    parse_comma_list(ts, ListDelimiter::Bracket, parse_constant_parameter)
}

pub(super) fn parse_constant_parameter(ts: &mut TokenStream) -> Result<ast::Constant, ParseError> {
    // Report `expected constant` (rather than `parse_expression`'s `expected expression`) for an
    // empty parameter slot like `T$op[]` or `T$op[int,]`.
    if matches!(ts.peek(), Some(Token::RBracket | Token::Comma)) {
        return Err(unexpected_syntax(ts, SyntaxExpectation::Constant));
    }
    parse_constant(ts)
}

/// Parse a constant, which is a type spec or an expression. The only expressions that start with a
/// type spec are `TypeSpec$` forms such as `array[int]$create(1)`. A lone identifier could name
/// either a type or a constant, so it's left for semantic analysis to resolve. A parenthesized
/// name can only be an expression.
pub(super) fn parse_constant(ts: &mut TokenStream) -> Result<ast::Constant, ParseError> {
    if let Some(typ) = try_parse_type_constant(ts)? {
        return Ok(ast::Constant::Type(typ));
    }
    let starts_with_identifier = matches!(ts.peek(), Some(Token::Identifier(_)));
    let exp = parse_expression(ts)?;
    Ok(match exp.node {
        ast::Expression::Primary(ast::Primary::Identifier(name)) if starts_with_identifier => {
            ast::Constant::Name(ast::Spanned::new(name, exp.span))
        }
        _ => ast::Constant::Expression(exp),
    })
}

/// Parse a reserved-keyword type spec when it is not the prefix of a `TypeSpec$` expression.
/// Leaves the stream untouched when returning `Ok(None)` or `Err(_)`.
fn try_parse_type_constant(ts: &mut TokenStream) -> Result<Option<ast::TypeSpec>, ParseError> {
    ts.attempt(|ts| {
        if !ts.peek().is_some_and(is_type_keyword) {
            return Ok(None);
        }
        // An expression can only begin with a type keyword once its type spec is complete, so any
        // error from `parse_typespec` is the precise diagnostic to report.
        let typ = parse_typespec(ts)?;
        Ok((!ts.is_next(&Token::Dollar)).then_some(typ))
    })
}

#[cfg(test)]
mod tests {
    use super::{parse_constant, parse_expression};
    use crate::lex::token::TokenKind;
    use crate::lex::Token;
    use crate::parser::ast::{Constant, Expression, Primary, TypeSpec};
    use crate::parser::{ParseError, SyntaxExpectation};
    use crate::testing::utils::spanned_stream;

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
        assert_eq!(error_range("point${};"), (7, 8));
        assert_eq!(error_range("point${x: 1,};"), (12, 13));
        assert_eq!(error_range("point${x 1};"), (9, 10));
        assert_eq!(error_range("point${x: };"), (10, 11));
        assert_eq!(error_range("point${x: 1 y: 2};"), (12, 13));
        assert_eq!(error_range("point${x: 1"), (11, 11));
    }

    #[test]
    fn field_constructor_span_ends_at_its_closing_brace() {
        let source = "point${x, y: 1};";
        let expression =
            parse_expression(&mut spanned_stream(source)).expect("source should parse");
        let span = expression.span.expect("field constructor span");
        assert_eq!((span.start.offset, span.end.offset), (0, source.len() - 1));
    }

    #[test]
    fn field_constructor_error_rolls_back_to_type_prefix() {
        let mut ts = spanned_stream("point${x: 1,};");
        let err = parse_expression(&mut ts).expect_err("trailing comma should fail");
        match err {
            ParseError::Located { error, span } => {
                assert_eq!(
                    *error,
                    ParseError::UnexpectedToken {
                        got: Token::RBrace,
                        want: TokenKind::Identifier,
                    }
                );
                assert_eq!((span.start.offset, span.end.offset), (12, 13));
            }
            other => panic!("expected located error, got {other:?}"),
        }
        assert_eq!(ts.peek(), Some(&Token::Identifier("point".to_owned())));
    }

    #[test]
    fn malformed_inline_record_type_in_constructor_keeps_precise_error() {
        let mut ts = spanned_stream("record[x int]${x: 1};");
        let err = parse_expression(&mut ts).expect_err("missing colon in record type should fail");
        match err {
            ParseError::Located { error, span } => {
                assert_eq!(
                    *error,
                    ParseError::UnexpectedSyntax {
                        got: Token::Int,
                        want: SyntaxExpectation::CommaOrColon,
                    }
                );
                assert_eq!((span.start.offset, span.end.offset), (9, 12));
            }
            other => panic!("expected located error, got {other:?}"),
        }
        assert_eq!(ts.peek(), Some(&Token::Record));
    }

    #[test]
    fn field_constructor_parses_as_constant_expression_and_chains_suffixes() {
        for source in ["point${x: 1}", "record[x: int]${x: 1}"] {
            let constant =
                parse_constant(&mut spanned_stream(source)).expect("constructor constant parses");
            assert!(matches!(
                constant,
                Constant::Expression(ref e)
                    if matches!(&e.node, Expression::Primary(Primary::FieldConstructor { .. }))
            ));
        }

        let chained = parse_expression(&mut spanned_stream("point${x: 1}[1](2);"))
            .expect("constructor with suffixes should parse");
        assert!(matches!(
            chained.node,
            Expression::Primary(Primary::Invocation { ref target, .. })
                if matches!(
                    target.as_ref(),
                    Primary::Index { target, .. }
                        if matches!(target.as_ref(), Primary::FieldConstructor { .. })
                )
        ));
    }

    #[test]
    fn array_constructor_error_rolls_back_to_type_prefix() {
        let mut ts = spanned_stream("array[int]$[1,];");
        let err = parse_expression(&mut ts).expect_err("trailing comma should fail");
        match err {
            ParseError::Located { error, span } => {
                assert_eq!(
                    *error,
                    ParseError::UnexpectedSyntax {
                        got: Token::RBracket,
                        want: SyntaxExpectation::Expression,
                    }
                );
                assert_eq!((span.start.offset, span.end.offset), (14, 15));
            }
            other => panic!("expected located error, got {other:?}"),
        }
        assert_eq!(ts.peek(), Some(&Token::Array));
    }

    #[test]
    fn missing_operation_constants_point_at_the_closing_bracket() {
        assert_eq!(error_range("int$op[];"), (7, 8));
        assert_eq!(error_range("int$op[int,];"), (11, 12));
    }

    #[test]
    fn index_errors_point_at_the_offending_token_or_eof() {
        assert_eq!(error_range("xs[]"), (3, 4));
        assert_eq!(error_range("xs()[1, 2]"), (6, 7));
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
    fn field_selection_errors_and_span_point_at_expected_ranges() {
        assert_eq!(error_range("p."), (2, 2));
        assert_eq!(error_range("p.if"), (2, 4));
        assert_eq!(error_range("p.int"), (2, 5));
        assert_eq!(error_range("p..x"), (2, 3));

        let source = "ps[1].field;";
        let expression =
            parse_expression(&mut spanned_stream(source)).expect("source should parse");
        let span = expression.span.expect("field selection span");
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
        let expression =
            parse_expression(&mut spanned_stream(source)).expect("source should parse");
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
        let expression =
            parse_expression(&mut spanned_stream(source)).expect("source should parse");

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

    #[test]
    fn parse_constant_distinguishes_names_types_and_type_expressions() {
        let bare = parse_constant(&mut spanned_stream("foo")).expect("bare name should parse");
        match bare {
            Constant::Name(spanned) => {
                assert_eq!(spanned.node, "foo");
                let span = spanned.span.expect("name span");
                assert_eq!((span.start.offset, span.end.offset), (0, 3));
            }
            other => panic!("expected Constant::Name, got {other:?}"),
        }

        let paren = parse_constant(&mut spanned_stream("(foo)")).expect("paren name should parse");
        assert!(matches!(
            paren,
            Constant::Expression(ref e)
                if matches!(&e.node, Expression::Primary(Primary::Identifier(name)) if name == "foo")
        ));

        let call = parse_constant(&mut spanned_stream("foo(1)")).expect("call should parse");
        assert!(matches!(
            call,
            Constant::Expression(ref e)
                if matches!(&e.node, Expression::Primary(Primary::Invocation { .. }))
        ));

        let scalar_type = parse_constant(&mut spanned_stream("int")).expect("int should parse");
        assert_eq!(scalar_type, Constant::Type(TypeSpec::Int));

        let array_type =
            parse_constant(&mut spanned_stream("array[int]")).expect("array type should parse");
        assert_eq!(
            array_type,
            Constant::Type(TypeSpec::Array(Box::new(TypeSpec::Int)))
        );

        let type_op = parse_constant(&mut spanned_stream("int$add"))
            .expect("type operation constant should parse");
        assert!(matches!(
            type_op,
            Constant::Expression(ref e)
                if matches!(
                    &e.node,
                    Expression::Primary(Primary::TypeOperation {
                        typ: TypeSpec::Int,
                        name,
                        parameters,
                    }) if name == "add" && parameters.is_empty()
                )
        ));
    }

    #[test]
    fn parse_constant_malformed_keyword_type_reports_span_and_restores_cursor() {
        let mut ts = spanned_stream("array int");
        let err = parse_constant(&mut ts).expect_err("malformed array type should fail");
        match err {
            ParseError::Located { error, span } => {
                assert_eq!(
                    *error,
                    ParseError::UnexpectedToken {
                        got: Token::Int,
                        want: TokenKind::LBracket,
                    }
                );
                assert_eq!((span.start.offset, span.end.offset), (6, 9));
            }
            other => panic!("expected located error, got {other:?}"),
        }
        assert_eq!(ts.peek(), Some(&Token::Array));
    }
}
