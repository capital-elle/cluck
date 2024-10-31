pub mod analyzer;
pub mod error;
pub mod library;
pub mod sem_tree;

mod typing;

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::lex::token::lex_src_or_die;
    use crate::lex::TokenStream;
    use crate::parser::parse_module;
    use crate::semantic::{analyzer, sem_tree};

    use serde::Serialize;

    #[allow(dead_code)]
    #[derive(Debug, Serialize)]
    struct TestGoodData {
        pub src: String,
        pub res: String,
        pub lib: String,
    }

    #[allow(dead_code)]
    #[derive(Debug, Serialize)]
    struct TestBadData {
        pub src: String,
        pub err: String,
    }

    #[test]
    fn test_good_data() {
        insta::glob!("test_inputs/good/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);
            let mut token_stream = TokenStream::new(tokens);

            let module = parse_module(&mut token_stream);
            assert!(module.is_ok());
            let ast = module.unwrap();
            let mut lib = crate::semantic::library::Library::new();
            lib.process_module("test_module", &ast)
                .expect("Failed to build library.");
            let mut analyzer = analyzer::Analyzer::new("test_module", &lib);
            let module = analyzer.analyze(&ast);
            let mut lib = crate::semantic::library::Library::new();
            lib.process_module("test_module", &ast)
                .expect("Failed to create library.");

            let r = TestGoodData {
                src: src_txt.to_owned(),
                res: format!("{:#?}", module.unwrap()),
                lib: lib.stable_string(),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_bad_data() {
        insta::glob!("test_inputs/bad/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);
            let mut token_stream = TokenStream::new(tokens);

            let module = parse_module(&mut token_stream);
            assert!(module.is_ok());
            let ast = module.unwrap();
            let mut lib = crate::semantic::library::Library::new();
            lib.process_module("test_module", &ast)
                .expect("Failed to build library.");
            let mut analyzer = analyzer::Analyzer::new("test_module", &lib);
            let module = analyzer.analyze(&ast);
            let r = TestBadData {
                src: src_txt.to_owned(),
                err: format!("{:#?}", module.unwrap_err()),
            };
            assert_pretty_snapshot!(r);
        })
    }
}
