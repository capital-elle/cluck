use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::{AnyValue, AnyValueEnum};

use super::error::CodeGenError;
use super::typespec::LLVMTypes;
use super::{CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

/// Codegeneration for a CLU module.   This includes the "module element" itself, but
/// also the other top level items that are defined at the module level (i.e. procs, iters, and
/// clusters)

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::Module
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        let mut last = Err(CodeGenError::Unimplemented);
        for c in &self.component {
            last = match c {
                sem_tree::TopLevelItem::Procedure(p) => p.codegen(context),
            };
        }
        last
    }
}

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::Procedure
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
        // create a new scope for the function
        context.new_scope();
        self.body.codegen(context)?;
        let last_block = fn_val.get_last_basic_block().unwrap();
        if last_block.get_terminator().is_none() {
            if self.returns.len() == 0 {
                context.pop_scope();
                context
                    .builder
                    .build_return(Some(&context.context.i64_type().const_zero()))
                    .or(Err(CodeGenError::LLVMError(
                        "Failed to generate return statement in LLVM.".to_owned(),
                    )))?;
            } else {
                context.pop_scope();
                return Err(CodeGenError::LLVMError(
                    format!(
                        "Function {} returns {:?}, but no return found.",
                        self.name, self.returns
                    )
                    .to_owned(),
                ));
            }
        }

        if !fn_val.verify(true) {
            return Err(CodeGenError::VerificationFailed);
        }
        Ok(fn_val.as_any_value_enum())
    }
}

fn create_proto_fn_val<'ctx>(
    proc: &sem_tree::Procedure,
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
    let ret_type = if proc.returns.len() > 0 {
        proc.returns[0].to_basic_type(context)
    } else {
        context.context.i64_type().into()
    };
    let fn_type = ret_type.fn_type(&llvm_args, false);
    let fn_val = context
        .module
        .add_function(&proc.name, fn_type, Some(Linkage::External));

    for (idx, param) in fn_val.get_param_iter().enumerate() {
        param.set_name(arg_names[idx]);
    }
    fn_val
}
