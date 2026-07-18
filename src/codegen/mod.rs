use std::cell::RefCell;
use std::collections::HashMap;

/// Codegen contains the structure and logic for generating LLVM IR from the AST.
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::values::{AnyValueEnum, BasicValueEnum, PointerValue};
use inkwell::AddressSpace;

use crate::semantic::sem_tree::{self, TypeSpec};

mod error;
pub use error::CodeGenError;
mod expression;
mod module;
mod routine;
mod statement;
mod typespec;

mod inkwell_utils;

#[derive(Debug)]
pub struct CodeGenContext<'ctx> {
    pub context: &'ctx Context,
    pub builder: Builder<'ctx>,
    pub module: Module<'ctx>,
    pub symbols: RefCell<Vec<HashMap<String, PointerValue<'ctx>>>>,
    pub type_map: RefCell<Vec<HashMap<String, sem_tree::TypeSpec>>>,

    ctr: RefCell<usize>,
}

impl<'ctx> CodeGenContext<'ctx> {
    pub fn new(context: &'ctx Context, mod_name: &str) -> Self {
        let builder = context.create_builder();
        let module = context.create_module(mod_name);
        let symbols = HashMap::new();
        Self {
            context,
            builder,
            module,
            symbols: RefCell::new(vec![symbols]),
            type_map: RefCell::new(vec![HashMap::new()]),
            ctr: RefCell::new(0),
        }
    }

    pub fn get_ir(&self) -> String {
        self.module.print_to_string().to_string()
    }

    pub fn get_name(&self, stem: &str) -> String {
        // use a dot to make sure it doesn't conflict with any user defined names
        let name = format!("{}.{}", stem, self.ctr.borrow());
        self.ctr.replace_with(|&mut x| x + 1);
        name
    }

    pub fn new_scope(&self) {
        self.symbols.borrow_mut().push(HashMap::new());
        self.type_map.borrow_mut().push(HashMap::new());
    }

    pub fn pop_scope(&self) {
        self.symbols.borrow_mut().pop();
        self.type_map.borrow_mut().pop();
    }

    pub fn add_symbol(
        &self,
        name: &str,
        ptr: PointerValue<'ctx>,
        typ: &sem_tree::TypeSpec,
    ) -> Result<(), CodeGenError> {
        let mut local_sym = self.symbols.borrow_mut();
        let symbols = local_sym.last_mut().unwrap();
        if symbols.contains_key(name) {
            return Err(CodeGenError::SymbolAlreadyDefined(name.to_owned()));
        }
        symbols.insert(name.to_owned(), ptr);

        let mut local_tm = self.type_map.borrow_mut();
        let tm = local_tm.last_mut().unwrap();
        tm.insert(name.to_owned(), typ.clone());
        Ok(())
    }

    pub fn load_for_symbol(&self, name: &str) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
        let var_loc = self
            .get_symbol(name)
            .ok_or(CodeGenError::SymbolNotFoundInScope(name.to_string()))?;

        let typ = self
            .get_type(name)
            .ok_or(CodeGenError::SymbolNotFoundInScope(name.to_string()))?;

        match typ {
            TypeSpec::Int => {
                let var_val = self
                    .builder
                    .build_load(self.context.i64_type(), var_loc, name)
                    .map_err(|_| {
                        CodeGenError::LLVMError("Failed to build load instruction".to_owned())
                    })?;
                Ok(var_val)
            }
            TypeSpec::Real => {
                let var_val = self
                    .builder
                    .build_load(self.context.f64_type(), var_loc, name)
                    .map_err(|_| {
                        CodeGenError::LLVMError("Failed to build load instruction".to_owned())
                    })?;
                Ok(var_val)
            }
            TypeSpec::Bool => {
                let var_val = self
                    .builder
                    .build_load(self.context.bool_type(), var_loc, name)
                    .map_err(|_| {
                        CodeGenError::LLVMError("Failed to build load instruction".to_owned())
                    })?;
                Ok(var_val)
            }
            TypeSpec::Char => {
                let var_val = self
                    .builder
                    .build_load(self.context.i8_type(), var_loc, name)
                    .map_err(|_| {
                        CodeGenError::LLVMError("Failed to build load instruction".to_owned())
                    })?;
                Ok(var_val)
            }
            TypeSpec::String | TypeSpec::Array(..) => {
                let var_val = self
                    .builder
                    .build_load(
                        self.context.ptr_type(AddressSpace::default()),
                        var_loc,
                        name,
                    )
                    .map_err(|_| {
                        CodeGenError::LLVMError("Failed to build load instruction".to_owned())
                    })?;
                Ok(var_val)
            }
            TypeSpec::Null => Err(CodeGenError::UnsupportedType),
        }
    }

    pub fn get_symbol(&self, name: &str) -> Option<PointerValue<'ctx>> {
        let sym_ref = self.symbols.borrow().clone();
        for scope in sym_ref {
            if scope.contains_key(name) {
                return scope.get(name).cloned();
            }
        }
        None
    }

    fn get_type(&self, name: &str) -> Option<sem_tree::TypeSpec> {
        let tm_ref = self.type_map.borrow().clone();
        for scope in tm_ref {
            if scope.contains_key(name) {
                return scope.get(name).cloned();
            }
        }
        None
    }

    pub fn make_top_level(&self, has_return: bool) -> Result<(), error::CodeGenError> {
        let fn_type = if has_return {
            self.context.i32_type().fn_type(&[], false)
        } else {
            self.context.void_type().fn_type(&[], false)
        };

        let start_up_function = self
            .module
            .get_function("start_up")
            .ok_or_else(|| error::CodeGenError::SymbolNotFoundInScope("start_up".to_owned()))?;

        let main_function = self.module.add_function("main", fn_type, None);
        let entry_block = self.context.append_basic_block(main_function, "entry");
        self.builder.position_at_end(entry_block);
        let call_result = self
            .builder
            .build_call(start_up_function, &[], "call_start_up")
            .map_err(|_| {
                error::CodeGenError::LLVMError("Failed to call start_up function.".to_owned())
            })?;

        if has_return {
            let val = call_result.try_as_basic_value().left().ok_or_else(|| {
                error::CodeGenError::LLVMError(
                    "start_up call did not produce a return value.".to_owned(),
                )
            })?;
            self.builder.build_return(Some(&val)).map_err(|_| {
                error::CodeGenError::LLVMError("Could not build return statement.".to_owned())
            })?;
        } else {
            self.builder.build_return(None).map_err(|_| {
                error::CodeGenError::LLVMError("Could not build return statement.".to_owned())
            })?;
        }
        Ok(())
    }
}

/// Trait to define the codegen functionality for an AST node.
pub trait CodeGen<'ctx, 'ir>
where
    'ctx: 'ir,
{
    fn codegen(
        &self,
        context: &CodeGenContext<'ctx>,
    ) -> Result<AnyValueEnum<'ir>, error::CodeGenError>;
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::codegen::CodeGen;
    use crate::lex::token::lex_src_or_die;
    use crate::lex::TokenStream;
    use crate::parser::parse_module;
    use crate::{assert_pretty_snapshot, codegen, semantic};

    use serde::Serialize;

    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub ir: String,
    }

    #[derive(Debug, Serialize)]
    struct TestError {
        pub src: String,
        pub error: String,
    }
    #[test]
    fn test_codegen() {
        insta::glob!("test_inputs/good/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);

            let mut token_stream = TokenStream::new(tokens);
            let ast_module = parse_module(&mut token_stream).expect("Failed to parse module.");
            let mut lib = crate::semantic::library::Library::new();
            lib.process_module("test_module", &ast_module)
                .expect("Failed to build library.");
            let mut analyzer = semantic::analyzer::Analyzer::new("test_module", &lib);
            let module = analyzer.analyze(&ast_module);
            let llvm_ctx = inkwell::context::Context::create();
            let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, "clu_module");
            _ = module.unwrap().codegen(&codegen_ctx);
            let r = TestData {
                src: src_txt.to_owned(),
                ir: codegen_ctx.get_ir(),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_codegen_failures() {
        insta::glob!("test_inputs/bad/*.clu", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);

            let mut token_stream = TokenStream::new(tokens);
            let ast_module = parse_module(&mut token_stream).unwrap();
            let mut lib = crate::semantic::library::Library::new();
            lib.process_module("test_module", &ast_module)
                .expect("Failed to build library.");
            let module =
                semantic::analyzer::Analyzer::new("test_module", &lib).analyze(&ast_module);

            // This will catch the semantic errors found during analysis
            if let Err(e) = module {
                let r = TestError {
                    src: src_txt.to_owned(),
                    error: format!("{:?}", e),
                };
                assert_pretty_snapshot!(r);
                return;
            }

            let llvm_ctx = inkwell::context::Context::create();
            let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, "clu_module");
            let res = module.unwrap().codegen(&codegen_ctx);
            let r = TestError {
                src: src_txt.to_owned(),
                error: format!("{:?}", res.unwrap_err()),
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

        let mut analyzer = semantic::analyzer::Analyzer::new("start_up_1.clu", &lib);
        let module = analyzer.analyze(&ast);

        let llvm_ctx = inkwell::context::Context::create();
        let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, "clu_module");
        _ = module.unwrap().codegen(&codegen_ctx);
        let r = TestData {
            src: src_txt.to_owned(),
            ir: codegen_ctx.get_ir(),
        };
        assert_pretty_snapshot!(r);
    }
}
