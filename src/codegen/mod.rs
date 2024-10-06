/// Codegen contains the structure and logic for generating LLVM IR from the AST.
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::values::AnyValueEnum;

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
