//! Code generation for a CLU module and its top-level procedures.
//! Iterators and clusters are not yet supported.

use inkwell::module::Linkage;
use inkwell::types::BasicType;
use inkwell::values::{AnyValue, AnyValueEnum};

use super::error::CodeGenError;
use super::typespec::{return_type, LLVMTypes};
use super::{proc_symbol, CodeGen, CodeGenContext};
use crate::semantic::sem_tree;

impl<'ctx> CodeGen<'ctx> for sem_tree::Module {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        for proto in &self.external_prototypes {
            declare_function(&proto.name, &proto.args, &proto.returns, context);
        }
        // Pre-declare every locally-defined procedure so that a call to one which appears
        // later in the file (a forward reference) can still find its declaration; each
        // procedure's own codegen below reuses this declaration via `get_function` rather
        // than creating a duplicate.
        for c in &self.components {
            match c {
                sem_tree::TopLevelItem::Procedure(p) => {
                    declare_procedure(p, context);
                }
            };
        }
        let mut last = Err(CodeGenError::Unimplemented);
        for c in &self.components {
            last = match c {
                sem_tree::TopLevelItem::Procedure(p) => p.codegen(context),
            };
        }
        last
    }
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Procedure {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        let fn_val = match context.module.get_function(&proc_symbol(&self.name)) {
            Some(f) => f,
            None => declare_procedure(self, context),
        };
        let bb_entry = context.context.append_basic_block(fn_val, "entry");
        context.builder.position_at_end(bb_entry);
        // create a new scope for the function
        context.new_scope(); // create the scope for the arguments.
        for ((name, typ), arg) in self
            .arg_list
            .iter()
            .flat_map(|d| d.params())
            .zip(fn_val.get_param_iter())
        {
            let var = context
                .builder
                .build_alloca(typ.to_basic_type(context), name)?;
            context.builder.build_store(var, arg)?;
            context.add_symbol(name, var, typ)?;
        }
        context.new_scope();
        self.body.codegen(context)?;
        context.pop_scope();

        // pop the scope for the arguments;
        context.pop_scope();
        // Nested control flow may append blocks after the current continuation.
        let current_block = context.builder.get_insert_block().unwrap();
        if current_block.get_terminator().is_none() {
            // For a routine with results, this keeps the LLVM structure valid. Tracking whether
            // all paths return a value should be handled in semantic analysis.
            let zero = return_type(&self.returns, context).const_zero();
            context.builder.build_return(Some(&zero))?;
        }

        if !fn_val.verify(true) {
            return Err(CodeGenError::VerificationFailed);
        }
        Ok(fn_val.as_any_value_enum())
    }
}

fn declare_procedure<'ctx>(
    proc: &sem_tree::Procedure,
    context: &CodeGenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    let arg_types = proc
        .arg_list
        .iter()
        .flat_map(|decl| decl.params())
        .map(|(_, typ)| typ);
    let fn_val = declare_function(&proc.name, arg_types, &proc.returns, context);

    for (param, name) in fn_val.get_param_iter().zip(
        proc.arg_list
            .iter()
            .flat_map(|decl| decl.params())
            .map(|(name, _)| name),
    ) {
        param.set_name(name);
    }
    fn_val
}

fn declare_function<'ctx, 'typ>(
    name: &str,
    args: impl IntoIterator<Item = &'typ sem_tree::TypeSpec>,
    returns: &[sem_tree::TypeSpec],
    context: &CodeGenContext<'ctx>,
) -> inkwell::values::FunctionValue<'ctx> {
    let llvm_args = args
        .into_iter()
        .map(|arg| arg.to_basic_type(context).into())
        .collect::<Vec<_>>();
    let fn_type = return_type(returns, context).fn_type(&llvm_args, false);
    context
        .module
        .add_function(&proc_symbol(name), fn_type, Some(Linkage::External))
}
