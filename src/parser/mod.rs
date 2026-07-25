pub mod ast;
mod body;
mod expression;
mod module;
mod routine;
mod statement;
mod typespec;

use std::fmt;

use crate::lex::token_stream::TokenError;
use crate::lex::{token::TokenKind, SourceSpan};
pub use module::parse_module;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxExpectation {
    CommaOrColon,
    CommaOrRightBracket,
    CommaOrRightParen,
}

impl fmt::Display for SyntaxExpectation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SyntaxExpectation::CommaOrColon => "comma or colon",
            SyntaxExpectation::CommaOrRightBracket => "comma or right bracket",
            SyntaxExpectation::CommaOrRightParen => "comma or right paren",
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
            ParseError::UnhandledCase => write!(f, "unhandled parse case"),
        }
    }
}

impl std::error::Error for ParseError {}

impl ParseError {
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
    use crate::lex::token::lex_src_or_die;
    use crate::lex::TokenStream;
    use crate::parser::parse_module;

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
        let tokens = lex_src_or_die("start_up = proc()\n  value: int := )\nend start_up");
        let mut token_stream = TokenStream::new(tokens);

        assert!(parse_module(&mut token_stream).is_err());
    }

    #[test]
    fn test_bad_parses() {
        insta::glob!("test_inputs/bad_inputs/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);
            let mut token_stream = TokenStream::new(tokens);

            let module = parse_module(&mut token_stream);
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
        insta::glob!("test_inputs/good_inputs/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);
            let mut token_stream = TokenStream::new(tokens);

            let module = parse_module(&mut token_stream);
            if module.is_err() {
                println!("Error: {:?}", module);
            }
            assert!(module.is_ok());
            let r = TestGoodData {
                src: src_txt.to_owned(),
                res: format!("{:#?}", module.unwrap()),
            };
            assert_pretty_snapshot!(r);
        })
    }
}
