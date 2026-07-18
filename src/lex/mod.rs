pub mod token;
pub mod token_stream;

use std::fmt;

// re-export the token and token_stream modules
pub use token::Token;
pub use token_stream::TokenStream;

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum LexicalError {
    InvalidIdentifier(String),
    #[default]
    InvalidToken,
}

impl fmt::Display for LexicalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::lex::token::{lex_src, lex_src_or_die};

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
