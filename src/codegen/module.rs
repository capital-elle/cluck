//! Codegeneration for a CLU module.   This includes the "module element" itself, but
//! also the other top level items that are defined at the module level (i.e. procs, iters, and
//! clusters)

use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::{AnyValue, AnyValueEnum};

use super::error::CodeGenError;
use super::typespec::LLVMTypes;
use super::{CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

impl<'ctx, 'ir> CodeGen<'ctx, 'ir> for sem_tree::Module
where
    'ctx: 'ir,
{
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ir>, CodeGenError> {
        for proto in &self.external_prototypes {
            create_proto_from_proto(proto, context);
        }
        // Pre-declare every locally-defined procedure so that a call to one which appears
        // later in the file (a forward reference) can still find its declaration; each
        // procedure's own codegen below reuses this declaration via `get_function` rather
        // than creating a duplicate.
        for c in &self.component {
            match c {
                sem_tree::TopLevelItem::Procedure(p) => {
                    create_proto_fn_val(p, context);
                }
            };
        }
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
        context.new_scope(); // create the scope for the arguments.
        let mut idx = 0;
        for d in &self.arg_list {
            for n in &d.names {
                let arg = fn_val.get_nth_param(idx as u32).unwrap();
                let var = context.builder.build_alloca(arg.get_type(), n).unwrap();
                context.builder.build_store(var, arg).map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate store statement in LLVM.".to_owned(),
                    )
                })?;
                context.add_symbol(n, var, &d.typ)?;
                idx += 1;
            }
        }
        context.new_scope();
        self.body.codegen(context)?;
        context.pop_scope();

        // pop the scope for the arguments;
        context.pop_scope();
        let last_block = fn_val.get_last_basic_block().unwrap();
        if last_block.get_terminator().is_none() {
            if self.returns.is_empty() {
                context
                    .builder
                    .build_return(Some(&context.context.i64_type().const_zero()))
                    .map_err(|_| {
                        CodeGenError::LLVMError(
                            "Failed to generate return statement in LLVM.".to_owned(),
                        )
                    })?;
            } else {
                // we put this here to make sure we have valid LLVM structure. Supporing tracking whether all
                // paths have some sort of return should be handled in the semantic analysis.
                let fn_ret = self.returns[0].to_basic_type(context);
                let zero_val = fn_ret.const_zero();
                context.builder.build_return(Some(&zero_val)).map_err(|_| {
                    CodeGenError::LLVMError(
                        "Failed to generate return statement in LLVM.".to_owned(),
                    )
                })?;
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
            llvm_args.push(llvm_type);
            arg_names.push(n);
        }
    }
    let ret_type = if !proc.returns.is_empty() {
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

fn create_proto_from_proto<'ctx>(
    proto: &sem_tree::Prototype,
    context: &CodeGenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    let mut llvm_args = vec![];
    for arg in proto.args.iter() {
        let llvm_type = arg.to_llvm_md_type(context);
        llvm_args.push(llvm_type);
    }

    let ret_type = if !proto.returns.is_empty() {
        // for now we just handle the first return type.
        proto.returns[0].to_basic_type(context)
    } else {
        context.context.i64_type().into()
    };

    let fn_type = ret_type.fn_type(&llvm_args, false);
    context
        .module
        .add_function(&proto.name, fn_type, Some(Linkage::External))
}
