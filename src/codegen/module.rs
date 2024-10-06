use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::{AnyValue, AnyValueEnum};

use super::error::CodeGenError;
use super::typespec::LLVMTypes;
use super::{typespec, CodeGen, CodeGenContext};
use crate::parser::ast;

/// Codegeneration for a CLU module.   This includes the "module element" itself, but
/// also the other top level items that are defined at the module level (i.e. procs, iters, and
/// clusters)

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for ast::Module
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        match &self.component {
            ast::TopLevelItem::Procedure(p) => p.codegen(context),
        }
    }
}

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for ast::Procedure
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        let fn_val = match context.module.get_function(&self.name) {
            Some(f) => f,
            None => create_proto_fn_val(self, context),
        };

        let bb_entry = context.context.append_basic_block(fn_val, "entry");
        context.builder.position_at_end(bb_entry);

        self.body.codegen(context)?;
        /*  temporary return 0``
                context
                    .builder
                    .build_return(Some(&context.context.i32_type().const_int(0, false)))
                    .or(Err(CodeGenError::BuildFailed(
                        "Building return statement failed.".to_owned(),
                    )))?;
        */
        if !fn_val.verify(true) {
            return Err(CodeGenError::VerificationFailed);
        }

        Ok(fn_val.as_any_value_enum())
    }
}

fn create_proto_fn_val<'ctx>(
    proc: &ast::Procedure,
    context: &CodeGenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    let mut llvm_args = vec![];
    let mut arg_names = vec![];
    for arg in proc.arg_list.iter() {
        for n in &arg.names {
            // one entry per name
            let llvm_type = arg.typ.to_llvm_md_type(context);
            llvm_args.push(llvm_type.clone());
            arg_names.push(n);
        }
    }
    let ret_type = proc.returns[0].to_basic_type(context);
    let fn_type = ret_type.fn_type(&llvm_args, false);
    let fn_val = context
        .module
        .add_function(&proc.name, fn_type, Some(Linkage::External));

    for (idx, param) in fn_val.get_param_iter().enumerate() {
        param.set_name(arg_names[idx]);
    }
    fn_val
}
