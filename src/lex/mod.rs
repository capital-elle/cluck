//! Lex CLU source into tokens and expose source spans, token streams, and lexical errors.

mod span;
pub mod token;
pub mod token_stream;

use std::fmt;

// re-export the token and token_stream modules
pub use span::{SourcePosition, SourceSpan};
pub use token::Token;
pub use token_stream::{SpannedToken, TokenStream};

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum LexicalError {
    Located {
        error: Box<LexicalError>,
        span: SourceSpan,
    },
    InvalidIdentifier(String),
    #[default]
    InvalidToken,
}

impl fmt::Display for LexicalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LexicalError::Located { error, span } => write!(f, "{error} at {span}"),
            LexicalError::InvalidIdentifier(s) => {
                write!(
                    f,
                    "invalid identifier '{s}' (identifiers cannot start with a digit)"
                )
            }
            LexicalError::InvalidToken => write!(f, "invalid token"),
        }
    }
}

impl std::error::Error for LexicalError {}

impl LexicalError {
    /// Attach a source span to this error, unless it already has one.
    pub fn at(self, span: SourceSpan) -> Self {
        if matches!(self, LexicalError::Located { .. }) {
            return self;
        }
        LexicalError::Located {
            error: Box::new(self),
            span,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::lex::token::{lex_src, lex_src_or_die, Token};
    use crate::lex::{LexicalError, SourceSpan};

    use serde::Serialize;

    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub tokens: String,
    }

    #[derive(Debug, Serialize)]
    struct ErrTestData {
        pub src: String,
        pub err: String,
    }

    #[test]
    fn located_error_keeps_its_original_span() {
        let original_span = SourceSpan::from_byte_range("bad token", 0..3);
        let outer_span = SourceSpan::from_byte_range("bad token", 4..9);
        let error = LexicalError::InvalidToken.at(original_span).at(outer_span);

        assert_eq!(
            error,
            LexicalError::Located {
                error: Box::new(LexicalError::InvalidToken),
                span: original_span,
            }
        );
    }

    #[test]
    fn char_literals_display_as_clu_source() {
        let shown: Vec<String> = [
            'a', ' ', '\'', '"', '\\', '\n', '\0', '\u{7f}', '\u{80}', '\u{ff}',
        ]
        .into_iter()
        .map(|c| Token::CharLiteral(c).to_string())
        .collect();
        assert_eq!(
            shown,
            [
                "'a'", "' '", "'\\''", "'\"'", "'\\\\'", "'\\n'", "'\\000'", "'\\177'", "'\\200'",
                "'\\377'"
            ]
        );
    }

    #[test]
    fn string_literals_display_as_clu_source() {
        let token = Token::StringLiteral("\u{c3}\u{a9} \"'\\\t~".to_owned());
        assert_eq!(token.to_string(), r#""\303\251 \"'\\\t~""#);
    }

    #[test]
    fn every_byte_literal_relexes_from_its_display() {
        for c in (0..=u8::MAX).map(char::from) {
            for token in [
                Token::CharLiteral(c),
                Token::StringLiteral(format!("{c}x{c}")),
            ] {
                assert_eq!(lex_src_or_die(&token.to_string()), [token]);
            }
        }
    }

    #[test]
    fn test_lex_files() {
        insta::glob!("test_inputs/good/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);
            let r = TestData {
                src: src_txt.to_owned(),
                tokens: format!("{:#?}", tokens),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_bad_lex_files() {
        insta::glob!("test_inputs/bad/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens: Vec<_> = lex_src(&src_txt).collect();
            let mut err = None;
            for t in tokens {
                if let Err(lex_err) = t {
                    err = Some(lex_err);
                    break;
                }
            }
            assert!(err.is_some());
            let r = ErrTestData {
                src: src_txt.to_owned(),
                err: format!("{:?}", err.unwrap()),
            };
            assert_pretty_snapshot!(r);
        })
    }
}
