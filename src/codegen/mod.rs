/// Codegen contains the structure and logic for generating LLVM IR from the AST.
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::values::AnyValueEnum;

mod error;
mod module;
mod typespec;

#[derive(Debug)]
pub struct CodeGenContext<'ctx> {
    pub context: &'ctx Context,
    pub builder: Builder<'ctx>,
    pub module: Module<'ctx>,
}

impl<'ctx> CodeGenContext<'ctx> {
    pub fn new(context: &'ctx Context) -> Self {
        let builder = context.create_builder();
        let module = context.create_module("clu_module");

        Self {
            context,
            builder,
            module,
        }
    }

    pub fn get_ir(&self) -> String {
        self.module.print_to_string().to_string()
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
