use std::cell::RefCell;
use std::collections::HashMap;

use error::CodeGenError;
/// Codegen contains the structure and logic for generating LLVM IR from the AST.
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::values::{AnyValueEnum, BasicValueEnum, PointerValue};

use crate::semantic::sem_tree::{self, TypeSpec};

mod error;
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
    pub symbols: RefCell<HashMap<String, PointerValue<'ctx>>>,
    pub type_map: RefCell<HashMap<String, sem_tree::TypeSpec>>,
}

impl<'ctx> CodeGenContext<'ctx> {
    pub fn new(context: &'ctx Context) -> Self {
        let builder = context.create_builder();
        let module = context.create_module("clu_module");
        let symbols = HashMap::new();
        Self {
            context,
            builder,
            module,
            symbols: RefCell::new(symbols),
            type_map: RefCell::new(HashMap::new()),
        }
    }

    pub fn get_ir(&self) -> String {
        self.module.print_to_string().to_string()
    }

    /// Reset the scope by clearing out the symbol map.  Since CLU doesn't allow variable redeclaration
    /// each proc has it's own scope that can be cleared out after the proc is done.
    /// This will need to be revisited for equates and own variables (especially at the cluser level)
    pub fn reset_scope(&self) {
        self.symbols.borrow_mut().clear();
    }

    pub fn add_symbol(
        &self,
        name: &str,
        ptr: PointerValue<'ctx>,
        typ: &sem_tree::TypeSpec,
    ) -> Result<(), CodeGenError> {
        if self.symbols.borrow().contains_key(name) {
            return Err(CodeGenError::SymbolAlreadyDefined(name.to_owned()));
        }
        self.symbols.borrow_mut().insert(name.to_owned(), ptr);
        self.type_map
            .borrow_mut()
            .insert(name.to_owned(), typ.clone());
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
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to build load instruction".to_owned(),
                    )))?;
                Ok(var_val)
            }
            TypeSpec::Real => {
                let var_val = self
                    .builder
                    .build_load(self.context.f64_type(), var_loc, name)
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to build load instruction".to_owned(),
                    )))?;
                Ok(var_val)
            }
            TypeSpec::Bool => {
                let var_val = self
                    .builder
                    .build_load(self.context.bool_type(), var_loc, name)
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to build load instruction".to_owned(),
                    )))?;
                Ok(var_val)
            }
            _ => todo!(),
        }
    }

    pub fn get_symbol(&self, name: &str) -> Option<PointerValue<'ctx>> {
        self.symbols.borrow().get(name).cloned()
    }

    fn get_type(&self, name: &str) -> Option<sem_tree::TypeSpec> {
        self.type_map.borrow().get(name).cloned()
    }

    pub fn make_top_level(&self, has_return: bool) {
        let fn_type = if has_return {
            self.context.i32_type().fn_type(&[], false)
        } else {
            self.context.void_type().fn_type(&[], false)
        };

        let start_up_function = self
            .module
            .get_function("start_up")
            .expect("Could not find start up function in the main module.");

        let main_function = self.module.add_function("main", fn_type, None);
        let entry_block = self.context.append_basic_block(main_function, "entry");
        self.builder.position_at_end(entry_block);
        let val = self
            .builder
            .build_call(start_up_function, &[], "call_start_up")
            .unwrap()
            .try_as_basic_value()
            .left()
            .unwrap();

        if has_return {
            self.builder
                .build_return(Some(&val))
                .expect("Could not build return statement.");
        } else {
            self.builder
                .build_return(None)
                .expect("Could build return statement.");
        }
    }

    /// Get the LLVM type for a given CLU type.
    pub fn type_for_clu_type(&self, typ: &TypeSpec) -> inkwell::types::BasicTypeEnum {
        match typ {
            TypeSpec::Int => self.context.i64_type().into(),
            TypeSpec::Bool => self.context.bool_type().into(),
            _ => unimplemented!(),
        }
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
    use crate::codegen::CodeGen;
    use crate::lex::token::lex_src_or_die;
    use crate::lex::TokenStream;
    use crate::parser::parse_module;
    use crate::{assert_pretty_snapshot, codegen, semantic};

    use serde::Serialize;

    #[allow(dead_code)]
    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub ir: String,
    }

    #[allow(dead_code)]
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
            let ast_module = parse_module(&mut token_stream);
            let module = semantic::analyzer::Analyzer::new().analyze(&ast_module.unwrap());
            let llvm_ctx = inkwell::context::Context::create();
            let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx);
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
            let ast_module = parse_module(&mut token_stream);
            let module = semantic::analyzer::Analyzer::new().analyze(&ast_module.unwrap());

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
            let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx);
            let res = module.unwrap().codegen(&codegen_ctx);
            let r = TestError {
                src: src_txt.to_owned(),
                error: format!("{:?}", res.unwrap_err()),
            };
            assert_pretty_snapshot!(r);
        })
    }
}
