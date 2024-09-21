mod ast;
mod module;

pub use ast::Module;
pub use module::parse_module;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    UnexpectedEOF,
    /// We came across a token that we did not expect.  want is a human consumable description of
    /// the token(s) we expected.
    UnexpectedToken {
        got: crate::lex::Token,
        want: String,
    },
}

#[cfg(test)]
mod tests {
    use crate::lex::token::lex_src_or_die;
    use crate::lex::TokenStream;
    use crate::parser::{parse_module, ParseError};
    #[allow(dead_code)]
    #[derive(Debug)]
    struct TestData {
        pub src: String,
        pub err: ParseError,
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
                err: module.unwrap_err(),
            };
            insta::assert_debug_snapshot!(r);
        })
    }
}
