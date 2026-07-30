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
        let fn_val = match context.module.get_function(&self.name) {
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
        let last_block = fn_val.get_last_basic_block().unwrap();
        if last_block.get_terminator().is_none() {
            if self.returns.is_empty() {
                context
                    .builder
                    .build_return(Some(&context.context.i64_type().const_zero()))?;
            } else {
                // we put this here to make sure we have valid LLVM structure. Supporing tracking whether all
                // paths have some sort of return should be handled in the semantic analysis.
                let fn_ret = self.returns[0].to_basic_type(context);
                let zero_val = fn_ret.const_zero();
                context.builder.build_return(Some(&zero_val))?;
            }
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
    // Only the first return value is lowered; multi-value returns are not yet supported. An empty
    // returns list is lowered to i64, matching the i64 zero emitted for fall-through in
    // sem_tree::Procedure::codegen.
    let ret_type = returns.first().map_or_else(
        || context.context.i64_type().into(),
        |typ| typ.to_basic_type(context),
    );
    let fn_type = ret_type.fn_type(&llvm_args, false);
    context
        .module
        .add_function(name, fn_type, Some(Linkage::External))
}
