//! Analyze parsed CLU modules, track library abstractions, and produce semantic trees for code generation.

pub mod analyzer;
pub mod builtins;
pub mod const_eval;
pub mod desugar;
pub mod error;
pub(crate) mod fingerprint;
pub mod instance;
pub mod library;
pub(crate) mod requirements;
pub mod sem_tree;

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::semantic::analyzer::Analyzer;
    use crate::semantic::library::Library;
    use crate::testing::utils::{
        analyze_located_str, analyze_str, analyze_with_library, diagnostic, for_each_fixture,
        parse_str, read_sibling_fixture, register_str, try_parse_located_equate_file_str,
        try_parse_located_str,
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
            let r = TestBadData {
                err: diagnostic(
                    analyze_located_str(&src_txt).expect_err("fixture should fail analysis"),
                ),
                src: src_txt,
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn long_requirement_chain_reports_the_missing_operation_at_the_end() {
        use std::fmt::Write as _;

        let mut src = String::from("run = proc () c0$test[c1]() end run\n");
        for i in 0..400 {
            writeln!(
                src,
                "c{i} = cluster is test rep = int
                    test = proc [t: type] () where t has test[c{}]: proctype ()
                    end test
                end c{i}",
                i + 2
            )
            .unwrap();
        }
        src.push_str("c400 = cluster is other rep = int other = proc () end other end c400\n");
        src.push_str("c401 = cluster is other rep = int other = proc () end other end c401\n");
        let error = analyze_str(&src).0.unwrap_err();
        assert!(
            error
                .to_string()
                .ends_with("type c400 has no operation 'test'")
        );
    }

    #[test]
    fn index_and_explicit_fetch_produce_the_same_semantic_tree() {
        let read = |expr| {
            let src = format!(
                "read = proc(xs: array[int], i: int) returns (int)\n\
                 return ({expr})\n\
                 end read"
            );
            analyze_str(&src).0.unwrap()
        };
        assert_eq!(read("xs[i]"), read("array[int]$fetch(xs, i)"));
    }

    #[test]
    fn element_update_and_explicit_store_produce_the_same_semantic_tree() {
        let update = |statement| {
            let src = format!(
                "update = proc(m: array[array[int]], i, j: int)\n\
                 {statement}\n\
                 end update"
            );
            analyze_str(&src).0.unwrap()
        };
        assert_eq!(
            update("m[i + 1] := m[j]"),
            update("array[array[int]]$store(m, i + 1, m[j])")
        );
    }

    #[test]
    fn field_read_and_explicit_get_produce_the_same_semantic_tree() {
        let read = |expr| {
            let src = format!(
                "inner = struct[x: int, name: string]\n\
                 outer = record[inner: inner, title: bool]\n\
                 read = proc(o: outer) returns (int)\n\
                     return ({expr})\n\
                 end read"
            );
            analyze_str(&src).0.unwrap()
        };
        assert_eq!(read("o.inner.x"), read("inner$get_x(outer$get_inner(o))"));
    }

    #[test]
    fn field_update_and_explicit_set_produce_the_same_semantic_tree() {
        let update = |statement| {
            let src = format!(
                "point = record[y, x: int]\n\
                 outer = record[pt: point, title: bool]\n\
                 update = proc(o: outer)\n\
                     {statement}\n\
                 end update"
            );
            analyze_str(&src).0.unwrap()
        };
        assert_eq!(
            update("o.pt.x := o.pt.y + 1"),
            update("point$set_x(outer$get_pt(o), int$add(point$get_y(outer$get_pt(o)), 1))")
        );
    }

    #[derive(Debug, Serialize)]
    struct EquateFileData {
        pub equ: String,
        pub src: String,
        pub res: String,
    }

    /// Analyze a fixture after adding the equates of its sibling `.equ` file to the library,
    /// returning the snapshot data and whether both steps succeeded.
    fn analyze_with_equate_file(path: &std::path::Path) -> (EquateFileData, bool) {
        let equ = std::fs::read_to_string(path.with_extension("equ")).unwrap();
        let src = std::fs::read_to_string(path).unwrap();
        let equates = try_parse_located_equate_file_str(&equ).expect("equate file should parse");
        let ast = try_parse_located_str(&src).expect("fixture should parse");
        let mut lib = Library::new();
        let res = lib
            .process_equate_file(&equates)
            .and_then(|()| lib.process_module("test_module", &ast))
            .map_err(diagnostic)
            .and_then(|()| {
                Analyzer::new("test_module", &lib)
                    .analyze(&ast)
                    .map(|module| format!("{module:#?}\n{}", lib.stable_string()))
                    .map_err(diagnostic)
            });
        let ok = res.is_ok();
        let res = res.unwrap_or_else(|error| error);
        (EquateFileData { equ, src, res }, ok)
    }

    #[test]
    fn test_good_equate_files() {
        for_each_fixture(file!(), "test_inputs/equate_files/good", |path| {
            let (data, ok) = analyze_with_equate_file(path);
            assert!(ok, "fixture should analyze: {}", data.res);
            assert_pretty_snapshot!(data);
        })
    }

    #[test]
    fn test_bad_equate_files() {
        for_each_fixture(file!(), "test_inputs/equate_files/bad", |path| {
            let (data, ok) = analyze_with_equate_file(path);
            assert!(!ok, "fixture should fail: {}", data.res);
            assert_pretty_snapshot!(data);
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

    #[test]
    fn cluster_types_resolve_across_modules() {
        let cluster_ast = parse_str(&read_sibling_fixture(
            file!(),
            "test_inputs/multiple/cluster_counter.clu",
        ));
        let src_txt = read_sibling_fixture(file!(), "test_inputs/multiple/cluster_client.clu");
        let client_ast = parse_str(&src_txt);
        let mut lib = Library::new();
        lib.declare_clusters("cluster_counter.clu", &cluster_ast)
            .expect("cluster should be declared");
        lib.process_module("cluster_client.clu", &client_ast)
            .expect("client module should register");
        lib.process_module("cluster_counter.clu", &cluster_ast)
            .expect("cluster module should register");

        let module = Analyzer::new("cluster_client.clu", &lib).analyze(&client_ast);

        let r = TestGoodData {
            src: src_txt,
            res: format!("{:#?}", module.unwrap()),
            lib: lib.stable_string(),
        };
        assert_pretty_snapshot!(r);
    }

    #[test]
    fn record_struct_signatures_ignore_field_order() {
        let callee_src =
            read_sibling_fixture(file!(), "test_inputs/multiple/record_struct_signature.clu");
        let mut lib = Library::new();
        register_str(&mut lib, "record_struct_signature.clu", &callee_src)
            .expect("callee module should register");

        let src_txt =
            read_sibling_fixture(file!(), "test_inputs/multiple/record_struct_caller.clu");
        let module = analyze_with_library(&src_txt, "record_struct_caller.clu", &mut lib);

        let r = TestGoodData {
            src: src_txt.to_owned(),
            res: format!("{:#?}", module.unwrap()),
            lib: lib.stable_string(),
        };
        assert_pretty_snapshot!(r);
    }
}
