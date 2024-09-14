use std::num::ParseIntError;

pub mod token;
pub mod token_stream;

#[derive(Default, Debug, Clone, PartialEq)]
pub enum LexicalError {
    InvalidInteger(ParseIntError),
    #[default]
    InvalidToken,
}

#[cfg(test)]
mod tests {
    use crate::lex::token::lex_src_or_die;
    use crate::lex::token::Token;

    #[derive(Debug)]
    struct TestData {
        pub src: String,
        pub tokens: Vec<Token>,
    }

    #[test]
    fn test_lex_files() {
        insta::glob!("test_inputs/lex/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);
            let r = TestData {
                src: src_txt.to_owned(),
                tokens,
            };
            insta::assert_debug_snapshot!(r);
        })
    }
}
