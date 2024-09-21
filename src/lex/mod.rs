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
    use crate::lex::token::Token;
    use crate::lex::token::{lex_src, lex_src_or_die};
    use crate::lex::LexicalError;

    #[allow(dead_code)]
    #[derive(Debug)]
    struct TestData {
        pub src: String,
        pub tokens: Vec<Token>,
    }

    #[allow(dead_code)]
    #[derive(Debug)]
    struct ErrTestData {
        pub src: String,
        pub err: LexicalError,
    }
    #[test]
    fn test_lex_files() {
        insta::glob!("test_inputs/good/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);
            let r = TestData {
                src: src_txt.to_owned(),
                tokens,
            };
            insta::assert_debug_snapshot!(r);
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
                err: err.unwrap(),
            };
            insta::assert_debug_snapshot!(r);
        })
    }
}
