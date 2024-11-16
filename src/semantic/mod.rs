pub mod analyzer;
pub mod desugar;
pub mod error;
pub mod library;
pub mod sem_tree;

mod typing;

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::assert_pretty_snapshot;
    use crate::lex::token::lex_src_or_die;
    use crate::lex::TokenStream;
    use crate::parser::parse_module;
    use crate::semantic::analyzer;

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
            println!("Testing file: {:?}", path);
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

            let r = TestGoodData {
                src: src_txt.to_owned(),
                res: format!("{:#?}", module.unwrap()),
                lib: lib.stable_string(),
            };
            assert_pretty_snapshot!(r);
            println!("Done testing file: {:?}", path);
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

    #[test]
    fn test_proto_definitions() {
        let current_file = file!(); // Get the full path to the current file
        let current_path = Path::new(current_file);

        // Get the directory of the current file
        let dir = current_path.parent().unwrap().to_str().unwrap();
        let test_path = std::path::Path::new(dir)
            .join("test_inputs")
            .join("multiple")
            .join("my_func_1.clu");
        println!("Test path: {:?}", test_path);
        let src_txt = std::fs::read_to_string(test_path).unwrap();

        let tokens = lex_src_or_die(&src_txt);
        let mut token_stream = TokenStream::new(tokens);
        let module = parse_module(&mut token_stream);
        assert!(module.is_ok());
        let ast = module.unwrap();
        let mut lib = crate::semantic::library::Library::new();
        lib.process_module("my_func_1.clu", &ast)
            .expect("Failed to build library.");

        let test_path = std::path::Path::new(dir)
            .join("test_inputs")
            .join("multiple")
            .join("start_up_1.clu");
        let src_txt = std::fs::read_to_string(test_path).unwrap();
        let tokens = lex_src_or_die(&src_txt);
        let mut token_stream = TokenStream::new(tokens);
        let module = parse_module(&mut token_stream);
        assert!(module.is_ok());
        let ast = module.unwrap();
        lib.process_module("start_up_1.clu", &ast)
            .expect("Failed to build library.");

        let mut analyzer = analyzer::Analyzer::new("start_up_1.clu", &lib);
        let module = analyzer.analyze(&ast);

        let r = TestGoodData {
            src: src_txt.to_owned(),
            res: format!("{:#?}", module.unwrap()),
            lib: lib.stable_string(),
        };
        assert_pretty_snapshot!(r);
    }
}
