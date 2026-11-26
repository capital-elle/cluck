//! Analyze parsed CLU modules, track library abstractions, and produce semantic trees for code generation.

pub mod analyzer;
pub mod builtins;
pub mod const_eval;
pub mod desugar;
pub mod error;
pub mod library;
pub mod sem_tree;

mod typing;

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::semantic::library::Library;
    use crate::testing::utils::{
        analyze_str, analyze_with_library, for_each_fixture, read_sibling_fixture, register_str,
    };

    use serde::Serialize;

    #[derive(Debug, Serialize)]
    struct TestGoodData {
        pub src: String,
        pub res: String,
        pub lib: String,
    }

    #[derive(Debug, Serialize)]
    struct TestBadData {
        pub src: String,
        pub err: String,
    }

    #[test]
    fn test_good_data() {
        for_each_fixture(file!(), "test_inputs/good", |path| {
            println!("Testing file: {:?}", path);
            let src_txt = std::fs::read_to_string(path).unwrap();
            let (module, lib) = analyze_str(&src_txt);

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
        for_each_fixture(file!(), "test_inputs/bad", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let (module, _) = analyze_str(&src_txt);
            let r = TestBadData {
                src: src_txt.to_owned(),
                err: format!("{:#?}", module.unwrap_err()),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_proto_definitions() {
        let first_src = read_sibling_fixture(file!(), "test_inputs/multiple/my_func_1.clu");
        let mut lib = Library::new();
        register_str(&mut lib, "my_func_1.clu", &first_src).expect("first module should register");

        let src_txt = read_sibling_fixture(file!(), "test_inputs/multiple/start_up_1.clu");
        let module = analyze_with_library(&src_txt, "start_up_1.clu", &mut lib);

        let r = TestGoodData {
            src: src_txt.to_owned(),
            res: format!("{:#?}", module.unwrap()),
            lib: lib.stable_string(),
        };
        assert_pretty_snapshot!(r);
    }

    #[test]
    fn signature_types_resolve_in_the_defining_module() {
        let callee_src =
            read_sibling_fixture(file!(), "test_inputs/multiple/type_equate_signature.clu");
        let mut lib = Library::new();
        register_str(&mut lib, "type_equate_signature.clu", &callee_src)
            .expect("callee module should register");

        let src_txt = read_sibling_fixture(file!(), "test_inputs/multiple/type_equate_caller.clu");
        let module = analyze_with_library(&src_txt, "type_equate_caller.clu", &mut lib);

        let r = TestGoodData {
            src: src_txt.to_owned(),
            res: format!("{:#?}", module.unwrap()),
            lib: lib.stable_string(),
        };
        assert_pretty_snapshot!(r);
    }
}
