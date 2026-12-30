//! Parse CLU token streams into an abstract syntax tree and report syntax errors.

pub mod ast;
mod body;
mod equate;
mod expression;
mod module;
mod statement;
mod typespec;

use std::fmt;

use crate::lex::token_stream::TokenError;
use crate::lex::{SourceSpan, Token, TokenStream, token::TokenKind};
pub use equate::parse_equate_file;
pub use module::parse_module;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxExpectation {
    ColonOrAssign,
    CommaOrColon,
    CommaOrRightBrace,
    CommaOrRightBracket,
    CommaOrRightParen,
    Constant,
    Equate,
    Expression,
    HasOrIn,
    TypeSet,
    OperationNameOrConstructor,
    ProcIterOrCluster,
    ProcOrIter,
}

impl fmt::Display for SyntaxExpectation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SyntaxExpectation::ColonOrAssign => "':' or ':='",
            SyntaxExpectation::CommaOrColon => "comma or colon",
            SyntaxExpectation::CommaOrRightBrace => "comma or right brace",
            SyntaxExpectation::CommaOrRightBracket => "comma or right bracket",
            SyntaxExpectation::CommaOrRightParen => "comma or right paren",
            SyntaxExpectation::Constant => "constant",
            SyntaxExpectation::Equate => "equate",
            SyntaxExpectation::Expression => "expression",
            SyntaxExpectation::HasOrIn => "has or in",
            SyntaxExpectation::TypeSet => "type set name or left brace",
            SyntaxExpectation::OperationNameOrConstructor => {
                "operation name, left bracket or left brace"
            }
            SyntaxExpectation::ProcIterOrCluster => "proc, iter or cluster",
            SyntaxExpectation::ProcOrIter => "proc or iter",
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    Located {
        error: Box<ParseError>,
        span: SourceSpan,
    },
    UnexpectedEOF,
    /// A single unexpected token kind.
    UnexpectedToken {
        got: crate::lex::Token,
        want: TokenKind,
    },
    /// A grammar position that accepts more than one token kind.
    UnexpectedSyntax {
        got: crate::lex::Token,
        want: SyntaxExpectation,
    },
    ExpectedTypeSpecifier {
        got: crate::lex::Token,
    },
    /// General parse failure.  This is a catch all for when we can't be more specific.
    ParseFailed(String),
    /// The name after `end` didn't match the name the block was opened with.
    EndNameMismatch {
        expected: String,
        got: String,
    },
    TypeSetNameMismatch {
        expected: String,
        got: String,
    },
    /// An equate file holds only equates, but this is a module header, such as a procedure's.
    ModuleInEquateFile(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Located { error, span } => write!(f, "{error} at {span}"),
            ParseError::UnexpectedEOF => write!(f, "unexpected end of file"),
            ParseError::UnexpectedToken { got, want } => {
                write!(f, "unexpected token {got}, expected {want}")
            }
            ParseError::UnexpectedSyntax { got, want } => {
                write!(f, "unexpected token {got}, expected {want}")
            }
            ParseError::ExpectedTypeSpecifier { got } => {
                write!(f, "unexpected token {got}, expected type specifier")
            }
            ParseError::ParseFailed(msg) => write!(f, "parse failed: {msg}"),
            ParseError::EndNameMismatch { expected, got } => write!(
                f,
                "mismatched name at 'end': expected '{expected}', got '{got}'"
            ),
            ParseError::TypeSetNameMismatch { expected, got } => write!(
                f,
                "mismatched name in type set: expected '{expected}', got '{got}'"
            ),
            ParseError::ModuleInEquateFile(name) => {
                write!(f, "module '{name}' cannot be defined in an equate file")
            }
        }
    }
}

impl std::error::Error for ParseError {}

impl ParseError {
    /// Attach a source span to this error, unless it already has one.
    pub fn at(self, span: Option<SourceSpan>) -> Self {
        if matches!(self, ParseError::Located { .. }) {
            return self;
        }
        match span {
            Some(span) => ParseError::Located {
                error: Box::new(self),
                span,
            },
            None => self,
        }
    }
}

impl From<TokenError> for ParseError {
    fn from(e: TokenError) -> Self {
        match e {
            TokenError::UnexpectedEOF { span } => ParseError::UnexpectedEOF.at(span),
            TokenError::UnexpectedToken { got, want, span } => {
                ParseError::UnexpectedToken { got, want }.at(span)
            }
        }
    }
}

/// Closing delimiter for comma-separated lists, pairing its token with its expected-syntax error.
#[derive(Clone, Copy)]
enum ListDelimiter {
    Paren,
    Bracket,
    Brace,
}

impl ListDelimiter {
    fn closing_token(self) -> &'static Token {
        match self {
            ListDelimiter::Paren => &Token::RParen,
            ListDelimiter::Bracket => &Token::RBracket,
            ListDelimiter::Brace => &Token::RBrace,
        }
    }

    fn separator_or_closing(self) -> SyntaxExpectation {
        match self {
            ListDelimiter::Paren => SyntaxExpectation::CommaOrRightParen,
            ListDelimiter::Bracket => SyntaxExpectation::CommaOrRightBracket,
            ListDelimiter::Brace => SyntaxExpectation::CommaOrRightBrace,
        }
    }
}

fn unexpected_syntax(ts: &TokenStream, want: SyntaxExpectation) -> ParseError {
    let span = ts.current_span();
    match ts.peek() {
        Some(got) => ParseError::UnexpectedSyntax {
            got: got.clone(),
            want,
        }
        .at(span),
        None => ParseError::UnexpectedEOF.at(span),
    }
}

/// Return the smallest span covering all present spans.
fn cover(spans: impl IntoIterator<Item = Option<SourceSpan>>) -> Option<SourceSpan> {
    spans.into_iter().flatten().reduce(SourceSpan::cover)
}

/// Parse the rest of a comma-separated list (`item, ... closing`) after `first` has been read,
/// consuming `closing`. After a trailing comma, `parse_item` supplies the error.
fn finish_comma_list<T>(
    ts: &mut TokenStream,
    first: T,
    delimiter: ListDelimiter,
    mut parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    let mut items = vec![first];
    while !ts.eat_if(delimiter.closing_token()) {
        if !ts.eat_if(&Token::Comma) {
            return Err(unexpected_syntax(ts, delimiter.separator_or_closing()));
        }
        items.push(parse_item(ts)?);
    }
    Ok(items)
}

/// Parse a non-empty comma-separated list (`item, ... closing`), consuming `closing`.
/// After a trailing comma, `parse_item` supplies the error.
fn parse_comma_list<T>(
    ts: &mut TokenStream,
    delimiter: ListDelimiter,
    mut parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    let first = parse_item(ts)?;
    finish_comma_list(ts, first, delimiter, parse_item)
}

/// Parse an optionally empty comma-separated list (`[ item, ... ] closing`), consuming `closing`.
/// After a trailing comma, `parse_item` supplies the error.
fn parse_optional_comma_list<T>(
    ts: &mut TokenStream,
    delimiter: ListDelimiter,
    parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    if ts.eat_if(delimiter.closing_token()) {
        return Ok(vec![]);
    }
    parse_comma_list(ts, delimiter, parse_item)
}

/// Parse `( item, item, ... )` with at least one item, such as a `returns` type list or the
/// values of a `return` statement.
fn parse_parenthesized_list<T>(
    ts: &mut TokenStream,
    parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    ts.expect_next(&Token::LParen)?;
    parse_comma_list(ts, ListDelimiter::Paren, parse_item)
}

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::lex::Token;
    use crate::parser::ast;
    use crate::testing::utils::{
        diagnostic, for_each_fixture, for_each_fixture_with_extension, parse_str, spanned_stream,
        try_parse_equate_file_str, try_parse_located_equate_file_str, try_parse_located_str,
        try_parse_str,
    };

    use serde::Serialize;

    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub err: String,
    }

    #[derive(Debug, Serialize)]
    struct TestGoodData {
        pub src: String,
        pub res: String,
    }

    #[test]
    fn parse_errors_leave_the_rejected_token_in_place() {
        for (source, rejected) in [
            ("p = proc() if true return end end p", Token::Return),
            ("p = proc(x int)", Token::Int),
            ("p = proc(x: array[])", Token::RBracket),
            ("p = proc() end 42", Token::IntegerLiteral(42)),
            ("p = proc() end q;", Token::Identifier("q".into())),
        ] {
            let mut stream = spanned_stream(source);
            assert!(super::parse_module(&mut stream).is_err(), "{source}");
            assert_eq!(stream.peek(), Some(&rejected), "{source}");
        }
    }

    #[test]
    fn invalid_initializer_returns_parse_error() {
        assert!(try_parse_str("start_up = proc()\n  value: int := )\nend start_up").is_err());
    }

    #[test]
    fn parenthesized_equate_span_includes_closing_paren() {
        let ast = try_parse_located_str("start_up = proc()\n  limit = (10);\nend start_up\n")
            .expect("source should parse");
        let ast::TopLevelItem::Procedure(proc) = &ast.components[0].node else {
            panic!("expected a procedure");
        };
        let span = proc.body.equates[0].span.expect("equate span");
        assert_eq!(span.to_string(), "line 2, columns 3-15");
    }

    #[test]
    fn test_bad_parses() {
        for_each_fixture(file!(), "test_inputs/bad_inputs", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let r = TestData {
                src: src_txt.to_owned(),
                err: diagnostic(
                    try_parse_located_str(&src_txt).expect_err("fixture should fail to parse"),
                ),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_good_parses() {
        for_each_fixture(file!(), "test_inputs/good_inputs", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let module = parse_str(&src_txt);
            let r = TestGoodData {
                src: src_txt.to_owned(),
                res: format!("{module:#?}"),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_good_equate_files() {
        for_each_fixture_with_extension(file!(), "test_inputs/equate_files/good", "equ", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let equates = try_parse_equate_file_str(&src_txt).expect("equate file should parse");
            let r = TestGoodData {
                src: src_txt.to_owned(),
                res: format!("{equates:#?}"),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_bad_equate_files() {
        for_each_fixture_with_extension(file!(), "test_inputs/equate_files/bad", "equ", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let r = TestData {
                src: src_txt.to_owned(),
                err: diagnostic(
                    try_parse_located_equate_file_str(&src_txt)
                        .expect_err("fixture should fail to parse"),
                ),
            };
            assert_pretty_snapshot!(r);
        })
    }
}
