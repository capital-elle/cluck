use std::num::ParseIntError;

pub mod token;
pub mod token_stream;

// re-export the token and token_stream modules
pub use token::Token;
pub use token_stream::TokenStream;

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum LexicalError {
    InvalidInteger(ParseIntError),
    InvalidIdentifier(String),
    #[default]
    InvalidToken,
}

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::lex::token::{lex_src, lex_src_or_die};

    use serde::Serialize;

    #[allow(dead_code)]
    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub tokens: String,
    }

    #[allow(dead_code)]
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
                if t.is_err() {
                    let lex_err = t.unwrap_err();
                    err = Some(lex_err.clone());
                    break;
                }
            }
            assert!(!err.is_none());
            let r = ErrTestData {
                src: src_txt.to_owned(),
                err: format!("{:?}", err.unwrap()),
            };
            let s = serde_yaml::to_string(&r).unwrap();
            assert_pretty_snapshot!(r);
        })
    }
}
