pub mod ast;
mod body;
mod expression;
mod module;
mod routine;
mod statement;
mod typespec;

use std::fmt;

use crate::lex::token_stream::TokenError;
pub use module::parse_module;

#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    UnexpectedEOF,
    /// We came across a token that we did not expect.  want is a human consumable description of
    /// the token(s) we expected.
    UnexpectedToken {
        got: crate::lex::Token,
        want: String,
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
            ParseError::UnexpectedEOF => write!(f, "unexpected end of file"),
            ParseError::UnexpectedToken { got, want } => {
                write!(f, "unexpected token {got}, expected {want}")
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

pub(in crate::parser) fn map_ts_error(e: TokenError) -> ParseError {
    match e {
        TokenError::UnexpectedEOF => ParseError::UnexpectedEOF,
        TokenError::UnexpectedType(got, want) => ParseError::UnexpectedToken { got, want },
        TokenError::UnexpectedToken(got, want) => ParseError::UnexpectedToken { got, want },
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
