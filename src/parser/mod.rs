//! Parse CLU token streams into an abstract syntax tree and report syntax errors.

pub mod ast;
mod body;
mod equate;
mod expression;
mod module;
mod routine;
mod statement;
mod typespec;

use std::fmt;

use crate::lex::token_stream::TokenError;
use crate::lex::{token::TokenKind, SourceSpan, Token, TokenStream};
pub use equate::parse_equate_file;
pub use module::parse_module;

/// Parse `( item, item, ... )` with at least one item, such as a `returns` type list or the
/// values of a `return` statement.
fn parse_parenthesized_list<T>(
    ts: &mut TokenStream,
    mut parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    ts.expect_next(&Token::LParen)?;
    let mut items = vec![parse_item(ts)?];
    while !ts.eat_if(&Token::RParen) {
        let span = ts.current_span();
        if !ts.eat_if(&Token::Comma) {
            let got = ts
                .advance()
                .ok_or_else(|| ParseError::UnexpectedEOF.at(span))?
                .clone();
            return Err(ParseError::UnexpectedSyntax {
                got,
                want: SyntaxExpectation::CommaOrRightParen,
            }
            .at(span));
        }
        items.push(parse_item(ts)?);
    }
    Ok(items)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxExpectation {
    ColonOrAssign,
    CommaOrColon,
    CommaOrRightBracket,
    CommaOrRightParen,
    Constant,
    Equate,
    Expression,
    OperationNameOrLeftBracket,
}

impl fmt::Display for SyntaxExpectation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SyntaxExpectation::ColonOrAssign => "':' or ':='",
            SyntaxExpectation::CommaOrColon => "comma or colon",
            SyntaxExpectation::CommaOrRightBracket => "comma or right bracket",
            SyntaxExpectation::CommaOrRightParen => "comma or right paren",
            SyntaxExpectation::Constant => "constant",
            SyntaxExpectation::Equate => "equate",
            SyntaxExpectation::Expression => "expression",
            SyntaxExpectation::OperationNameOrLeftBracket => "operation name or left bracket",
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
    /// An equate file holds only equates, but this is a module header, such as a procedure's.
    ModuleInEquateFile(String),
    UnhandledCase,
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
            ParseError::ModuleInEquateFile(name) => {
                write!(f, "module '{name}' cannot be defined in an equate file")
            }
            ParseError::UnhandledCase => write!(f, "unhandled parse case"),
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
            TokenError::UnexpectedType { got, want, span } => {
                ParseError::UnexpectedToken { got, want }.at(span)
            }
            TokenError::UnexpectedToken { got, want, span } => {
                ParseError::UnexpectedToken { got, want }.at(span)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::testing::utils::{
        for_each_fixture, for_each_fixture_with_extension, parse_str, try_parse_equate_file_str,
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
    fn invalid_initializer_returns_parse_error() {
        assert!(try_parse_str("start_up = proc()\n  value: int := )\nend start_up").is_err());
    }

    #[test]
    fn test_bad_parses() {
        for_each_fixture(file!(), "test_inputs/bad_inputs", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let module = try_parse_str(&src_txt);
            assert!(module.is_err());
            let r = TestData {
                src: src_txt.to_owned(),
                err: format!("{:?}", module.unwrap_err()),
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
                err: format!("{:?}", try_parse_equate_file_str(&src_txt).unwrap_err()),
            };
            assert_pretty_snapshot!(r);
        })
    }
}
