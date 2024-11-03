pub mod ast;
mod body;
mod expression;
mod module;
mod routine;
mod statement;
mod typespec;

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
    /// Gernal parse failure.  This is a catch all for when we can't be more specific.
    ParseFailed(String),
    /// Yes, it's weird to have a semantic error in the parser, but it's a good place to catch
    /// certain problems like a mismatch in the name associated with the end.
    SemanticError(String),
    UnhandledCase,
}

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

    #[allow(dead_code)]
    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub err: String,
    }

    #[allow(dead_code)]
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
            if !module.is_ok() {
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
