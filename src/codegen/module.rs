//! Code generation for a CLU module: its procedures, iterators and clusters.

use inkwell::module::Linkage;
use inkwell::types::BasicTypeEnum;
use inkwell::values::{AnyValue, AnyValueEnum, FunctionValue};
use inkwell::AddressSpace;

use super::builtin::decode_word;
use super::error::CodeGenError;
use super::expression::codegen_string_literal;
use super::outcome::{
    buffer_slots, caller_buffer, return_status, routine_type, store_slot, FAILURE, NORMAL,
};
use super::routine::bind_own_vars;
use super::typespec::LLVMTypes;
use super::{iter_symbol, proc_symbol, CodeGen, CodeGenContext, ProcSignature};
use crate::semantic::sem_tree;

impl<'ctx> CodeGen<'ctx> for sem_tree::Module {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        for proto in &self.external_prototypes {
            declare_function(
                &proto.name,
                &proto.args,
                &proto.returns,
                &proto.signals,
                context,
            )?;
        }
        // Pre-declare every locally-defined procedure so that a call to one which appears
        // later in the file (a forward reference) can still find its declaration; each
        // procedure's own codegen below reuses this declaration rather than creating a duplicate.
        for procedure in self.components.iter().flat_map(|c| c.procedures()) {
            declare_procedure(procedure, context)?;
        }
        let mut last = Err(CodeGenError::Unimplemented);
        for c in &self.components {
            last = Ok(match c {
                sem_tree::TopLevelItem::Procedure(p) => p.codegen(context)?,
                sem_tree::TopLevelItem::Iterator(i) => i.codegen(context)?,
                sem_tree::TopLevelItem::Cluster(c) => c.codegen(context)?,
            });
        }
        last
    }
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Cluster {
    /// Emit each routine, where the cluster's own variables are in scope.
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        context.with_scope(|| {
            bind_own_vars(&self.name, &self.own_vars, context)?;
            let mut last = Err(CodeGenError::Unimplemented);
            for routine in &self.routines {
                last = Ok(match routine {
                    sem_tree::Routine::Procedure(p) => p.codegen_routine(Some(self), context)?,
                    sem_tree::Routine::Iterator(i) => i.codegen_routine(Some(self), context)?,
                });
            }
            last
        })
    }
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Procedure {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        self.codegen_routine(None, context)
    }
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Iter {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        self.codegen_routine(None, context)
    }
}

impl sem_tree::Procedure {
    /// Emit the procedure, which is one of `cluster`'s routines if that is given.
    fn codegen_routine<'ctx>(
        &self,
        cluster: Option<&sem_tree::Cluster>,
        context: &CodeGenContext<'ctx>,
    ) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        // This finds the module's forward declaration, after checking that it matches.
        let fn_val = declare_procedure(self, context)?;
        let routine = RoutineDef {
            name: &self.name,
            arg_list: &self.arg_list,
            returns: &self.returns,
            signals: &self.signals,
            body: &self.body,
        };
        routine.codegen(fn_val, cluster, context)
    }
}

impl sem_tree::Iter {
    /// Emit the iterator, which is one of `cluster`'s routines if that is given.
    fn codegen_routine<'ctx>(
        &self,
        cluster: Option<&sem_tree::Cluster>,
        context: &CodeGenContext<'ctx>,
    ) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        let fn_val = declare_iterator(self, context)?;
        // An iterator returns no results, so reaching the end of its body finishes it normally
        // (cluck_internals/iterators.md).
        let routine = RoutineDef {
            name: &self.name,
            arg_list: &self.arg_list,
            returns: &[],
            signals: &self.signals,
            body: &self.body,
        };
        routine.codegen(fn_val, cluster, context)
    }
}

/// The parts of a procedure or iterator that emitting its body reads.
struct RoutineDef<'a> {
    name: &'a str,
    arg_list: &'a [sem_tree::Decl],
    returns: &'a [sem_tree::TypeSpec],
    signals: &'a [sem_tree::ExceptionSpec],
    body: &'a sem_tree::RoutineBody,
}

impl RoutineDef<'_> {
    /// Emit the routine into `fn_val`, its declared function.
    fn codegen<'ctx>(
        &self,
        fn_val: FunctionValue<'ctx>,
        cluster: Option<&sem_tree::Cluster>,
        context: &CodeGenContext<'ctx>,
    ) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        if fn_val.get_first_basic_block().is_some() {
            return Err(CodeGenError::SymbolAlreadyDefined(self.name.to_owned()));
        }
        let cluster_own_vars = cluster.map_or(&[][..], |cluster| &cluster.own_vars);
        let slots = buffer_slots(cluster_own_vars, self.body, context)?;
        let bb_entry = context.context.append_basic_block(fn_val, "entry");
        context.builder.position_at_end(bb_entry);
        if slots > 0 {
            let buffer_type = context.context.i64_type().array_type(slots);
            context
                .outcome_buffer
                .set(Some(context.builder.build_alloca(buffer_type, "buffer")?));
        }
        context.routine_signals.replace(self.signals.to_vec());
        let body_result = context.with_scope(|| self.codegen_body(fn_val, cluster, context));
        context.outcome_buffer.set(None);
        context.routine_signals.take();
        body_result?;

        if !fn_val.verify(true) {
            return Err(CodeGenError::VerificationFailed);
        }
        Ok(fn_val.as_any_value_enum())
    }

    /// Emit the arguments and the body into the entry block, inside the arguments' scope.
    fn codegen_body<'ctx>(
        &self,
        fn_val: FunctionValue<'ctx>,
        cluster: Option<&sem_tree::Cluster>,
        context: &CodeGenContext<'ctx>,
    ) -> Result<(), CodeGenError> {
        let params = self
            .arg_list
            .iter()
            .flat_map(|decl| decl.names.iter().map(move |name| (name, decl)));
        // The formals come last, after the caller's outcome buffer and, in an iterator, the body
        // function and its environment.
        let leading = fn_val.count_params() as usize - params.clone().count();
        for ((name, decl), arg) in params.zip(fn_val.get_param_iter().skip(leading)) {
            let value = match &decl.abstract_typ {
                None => arg,
                // A `cvt` formal arrives as a cluster word, which the body sees as the rep.
                Some(sem_tree::TypeSpec::Cluster(_)) => {
                    decode_word(arg.into_int_value(), &decl.typ, context)?
                }
                Some(typ) => {
                    return Err(CodeGenError::BuildFailed(format!(
                        "formal '{name}' converts from {typ}, which is not a cluster type"
                    )))
                }
            };
            let var = context
                .builder
                .build_alloca(decl.typ.to_basic_type(context), name)?;
            context.builder.build_store(var, value)?;
            context.add_symbol(name, var, &decl.typ)?;
        }
        context.with_scope(|| self.body.codegen(self.name, cluster, context))?;

        // Nested control flow may append blocks after the current continuation.
        if context.current_block()?.get_terminator().is_none() {
            if self.returns.is_empty() {
                return_status(NORMAL, context)?;
            } else {
                // Reaching the end of a procedure with results signals failure (§13.1).
                let message = codegen_string_literal(b"no return values", context);
                store_slot(
                    caller_buffer(context)?,
                    0,
                    message.into_pointer_value().into(),
                    &sem_tree::TypeSpec::String,
                    context,
                )?;
                return_status(FAILURE, context)?;
            }
        }
        Ok(())
    }
}

fn declare_procedure<'ctx>(
    proc: &sem_tree::Procedure,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let arg_types = proc
        .arg_list
        .iter()
        .flat_map(|decl| decl.names.iter().map(|_| decl.outside_typ()));
    let declared = context
        .module
        .get_function(&proc_symbol(&proc.name))
        .is_some();
    let fn_val = declare_function(&proc.name, arg_types, &proc.returns, &proc.signals, context)?;
    if declared {
        return Ok(fn_val);
    }

    let mut params = fn_val.get_param_iter();
    if let Some(out) = params.next() {
        out.set_name("out");
    }
    for (param, name) in params.zip(
        proc.arg_list
            .iter()
            .flat_map(|decl| decl.params())
            .map(|(name, _)| name),
    ) {
        param.set_name(name);
    }
    Ok(fn_val)
}

/// Declare a CLU iterator, or find its existing declaration. Besides `%out`, an iterator takes the
/// body function of the `for` statement that runs it and that function's environment, before its
/// formals (cluck_internals/iterators.md).
fn declare_iterator<'ctx>(
    iter: &sem_tree::Iter,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let ptr = context.context.ptr_type(AddressSpace::default());
    let mut llvm_args: Vec<BasicTypeEnum> = vec![ptr.into(), ptr.into()];
    llvm_args.extend(
        iter.arg_list
            .iter()
            .flat_map(|decl| decl.names.iter().map(|_| decl.outside_typ()))
            .map(|typ| typ.to_basic_type(context)),
    );
    let fn_type = routine_type(&llvm_args, context);
    let symbol = iter_symbol(&iter.name);
    if let Some(existing) = context.module.get_function(&symbol) {
        if existing.get_type() == fn_type {
            return Ok(existing);
        }
        return Err(CodeGenError::SymbolAlreadyDefined(iter.name.clone()));
    }
    let fn_val = context
        .module
        .add_function(&symbol, fn_type, Some(Linkage::External));
    let names = ["out", "body", "env"].into_iter().chain(
        iter.arg_list
            .iter()
            .flat_map(|decl| decl.names.iter().map(String::as_str)),
    );
    for (param, name) in fn_val.get_param_iter().zip(names) {
        param.set_name(name);
    }
    Ok(fn_val)
}

/// Declare a CLU procedure, or find its existing declaration. A declaration with a different
/// signature is an error, since every call site sizes its buffer and numbers the statuses from
/// the recorded signature.
fn declare_function<'ctx, 'typ>(
    name: &str,
    args: impl IntoIterator<Item = &'typ sem_tree::TypeSpec>,
    returns: &[sem_tree::TypeSpec],
    signals: &[sem_tree::ExceptionSpec],
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let signature = ProcSignature {
        returns: returns.to_vec(),
        signals: signals.to_vec(),
    };
    let llvm_args = args
        .into_iter()
        .map(|arg| arg.to_basic_type(context))
        .collect::<Vec<_>>();
    let fn_type = routine_type(&llvm_args, context);
    let symbol = proc_symbol(name);
    if let Some(existing) = context.module.get_function(&symbol) {
        if existing.get_type() == fn_type && context.recorded_signature(name) == Some(signature) {
            return Ok(existing);
        }
        return Err(CodeGenError::SymbolAlreadyDefined(name.to_owned()));
    }
    context.register_proc(name, signature);
    Ok(context
        .module
        .add_function(&symbol, fn_type, Some(Linkage::External)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::sem_tree::{
        Expression, Primary, Procedure, RoutineBody, Statement, TopLevelItem, TypeSpec,
        TypedExpression,
    };
    use crate::testing::utils::snapshot_codegen_context;

    #[test]
    fn earlier_procedure_error_is_reported() {
        let module = sem_tree::Module {
            components: vec![
                TopLevelItem::Procedure(Procedure {
                    name: "bad".to_owned(),
                    arg_list: vec![],
                    returns: vec![TypeSpec::Int],
                    signals: vec![],
                    body: RoutineBody {
                        own_vars: vec![],
                        statements: vec![Statement::Return(vec![TypedExpression {
                            typ: TypeSpec::Int,
                            exp: Expression::Primary(Primary::Identifier("missing".to_owned())),
                        }])],
                    },
                }),
                TopLevelItem::Procedure(Procedure {
                    name: "good".to_owned(),
                    arg_list: vec![],
                    returns: vec![TypeSpec::Int],
                    signals: vec![],
                    body: RoutineBody {
                        own_vars: vec![],
                        statements: vec![Statement::Return(vec![TypedExpression {
                            typ: TypeSpec::Int,
                            exp: Expression::Primary(Primary::IntLiteral(0)),
                        }])],
                    },
                }),
            ],
            external_prototypes: vec![],
        };
        let llvm_ctx = inkwell::context::Context::create();
        let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
        assert_eq!(
            module.codegen(&codegen_ctx).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing".to_owned())
        );
    }
}
