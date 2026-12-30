//! Code generation for a CLU module: its procedures, iterators and clusters.

use std::collections::HashSet;

use inkwell::AddressSpace;
use inkwell::llvm_sys::core::LLVMSetSection;
use inkwell::module::Linkage;
use inkwell::types::{BasicTypeEnum, FunctionType};
use inkwell::values::{AnyValue, AnyValueEnum, AsValueRef, FunctionValue, GlobalValue};

use super::builtin::decode_word;
use super::error::CodeGenError;
use super::expression::codegen_string_literal;
use super::instance::define_routine;
use super::outcome::{
    FAILURE, NORMAL, caller_buffer, return_status, routine_storage, routine_type, store_slot,
};
use super::routine::bind_own_vars;
use super::routine_value::{define_record, emit_adapter, routine_record};
use super::{CodeGen, CodeGenContext, FunctionState, Outputs, Signature, iter_symbol, proc_symbol};
use crate::semantic::sem_tree::{self, LinkTarget};

fn top_level_name(item: &sem_tree::TopLevelItem) -> &str {
    match item {
        sem_tree::TopLevelItem::Procedure(p) => &p.name,
        sem_tree::TopLevelItem::Iterator(i) => &i.name,
        sem_tree::TopLevelItem::Cluster(c) => &c.name,
    }
}

fn def_marker_symbol(name: &str) -> String {
    format!("CLU_v1_def_{name}")
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Module {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        // A duplicate must leave a reused context free of the rejected module's declarations.
        let mut seen = HashSet::new();
        for component in &self.components {
            let name = top_level_name(component);
            let symbol = def_marker_symbol(name);
            if !seen.insert(name) || context.module.get_global(&symbol).is_some() {
                return Err(CodeGenError::SymbolAlreadyDefined(name.to_owned()));
            }
        }
        check_reference_globals(context, &self.external_prototypes)?;
        for proto in &self.external_prototypes {
            declare_function(&proto.name, proto.target, proto.signature.clone(), context)?;
        }
        for component in &self.components {
            match component {
                sem_tree::TopLevelItem::Procedure(p) => {
                    declare_procedure(p, context)?;
                }
                sem_tree::TopLevelItem::Iterator(i) => {
                    declare_iterator(i, context)?;
                }
                sem_tree::TopLevelItem::Cluster(cluster) => {
                    for routine in &cluster.routines {
                        match routine {
                            sem_tree::Routine::Procedure(p) => declare_procedure(p, context)?,
                            sem_tree::Routine::Iterator(i) => declare_iterator(i, context)?,
                        };
                    }
                }
            }
        }
        let mut last = Err(CodeGenError::Unimplemented);
        for c in &self.components {
            let value = match c {
                sem_tree::TopLevelItem::Procedure(p) => p.codegen(context)?,
                sem_tree::TopLevelItem::Iterator(i) => i.codegen(context)?,
                sem_tree::TopLevelItem::Cluster(c) => c.codegen(context)?,
            };
            // Different fingerprints must not let two implementations of one abstraction link.
            let symbol = def_marker_symbol(top_level_name(c));
            let byte = context.context.i8_type();
            let marker = context.module.add_global(byte, None, &symbol);
            marker.set_constant(true);
            marker.set_initializer(&byte.const_zero());
            last = Ok(value);
        }
        retain_external_references(context, &self.external_prototypes);
        last
    }
}

const TABLE: &str = "CLU_v1_references";
const USED: &str = "llvm.used";

fn check_reference_globals(
    context: &CodeGenContext<'_>,
    prototypes: &[sem_tree::Prototype],
) -> Result<(), CodeGenError> {
    let routines = context.routines.borrow();
    if !prototypes.iter().any(|p| {
        p.target == LinkTarget::Compiled
            && routines
                .get(&p.name)
                .is_none_or(|r| r.function.count_basic_blocks() == 0)
    }) {
        return Ok(());
    }
    let ptr = context.context.ptr_type(AddressSpace::default());
    let used = context.module.get_global(USED);
    if let Some(used) = used {
        let previous = context
            .module
            .get_global(TABLE)
            .ok_or_else(|| CodeGenError::SymbolAlreadyDefined(USED.into()))?;
        let pointer = previous.as_pointer_value();
        if pointer.get_type() != ptr
            || used.get_initializer() != Some(ptr.const_array(&[pointer]).into())
        {
            return Err(CodeGenError::SymbolAlreadyDefined(USED.into()));
        }
    } else if context.module.get_global(TABLE).is_some() {
        return Err(CodeGenError::SymbolAlreadyDefined(TABLE.into()));
    }
    Ok(())
}

/// A folded comparison or unreachable call can leave no instructions referring to a routine.
/// Keep its relocation even when the linker discards unused sections.
fn retain_external_references<'ctx>(
    context: &CodeGenContext<'ctx>,
    prototypes: &[sem_tree::Prototype],
) {
    let routines = context.routines.borrow();
    let mut references: Vec<_> = prototypes
        .iter()
        .filter(|p| p.target == LinkTarget::Compiled)
        .map(|p| routines[&p.name].function)
        .filter(|f| f.count_basic_blocks() == 0)
        .map(|f| f.as_global_value().as_pointer_value())
        .collect();
    if references.is_empty() {
        return;
    }

    // A reused context chains the tables through a single llvm.used entry. Keep existing
    // globals alive because callers can hold their LLVM handles across codegen calls.
    let ptr = context.context.ptr_type(AddressSpace::default());
    let used = context.module.get_global(USED);
    if let Some(previous) = context.module.get_global(TABLE) {
        previous.set_name("CLU_v1_previous_references");
        references.push(previous.as_pointer_value());
    }
    let values = ptr.const_array(&references);
    let table = context.module.add_global(values.get_type(), None, TABLE);
    table.set_initializer(&values);
    table.set_constant(true);
    table.set_linkage(Linkage::Internal);
    let entry = ptr.const_array(&[table.as_pointer_value()]);
    let used = used.unwrap_or_else(|| {
        let global = context.module.add_global(entry.get_type(), None, USED);
        global.set_linkage(Linkage::Appending);
        // On a macOS host, inkwell's set_section rewrites this to ",llvm.metadata" whatever the
        // target, and LLVM won't link appending globals whose sections differ.
        // SAFETY: the global is live and the section name is a static C string.
        unsafe { LLVMSetSection(global.as_value_ref(), c"llvm.metadata".as_ptr()) };
        global
    });
    used.set_initializer(&entry);
}

impl<'ctx> CodeGen<'ctx> for sem_tree::Cluster {
    /// Emit each routine, where the cluster's own variables are in scope.
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
        let parameters = match self.routines.first() {
            Some(sem_tree::Routine::Procedure(p)) => &p.parameters,
            Some(sem_tree::Routine::Iterator(i)) => &i.parameters,
            None => return Err(CodeGenError::Unimplemented),
        };
        let count = parameters.partition_point(|p| p.id().owner == self.name);
        context.with_scope(|| {
            if count > 0 {
                super::instance::define_cluster(
                    &self.name,
                    &parameters[..count],
                    &self.own_vars,
                    context,
                )?;
            } else {
                bind_own_vars(&self.name, &self.own_vars, context)?;
            }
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
            word_args: !self.parameters.is_empty(),
            parameters: &self.parameters,
            has_operations: !self.parameters.required.is_empty(),
            arg_list: &self.arg_list,
            returns: &self.returns,
            signals: &self.signals,
            body: &self.body,
        };
        emit_routine(fn_val, &routine, cluster, context)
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
            word_args: !self.parameters.is_empty(),
            parameters: &self.parameters,
            has_operations: !self.parameters.required.is_empty(),
            arg_list: &self.arg_list,
            returns: &[],
            signals: &self.signals,
            body: &self.body,
        };
        emit_routine(fn_val, &routine, cluster, context)
    }
}

fn emit_routine<'ctx>(
    fn_val: FunctionValue<'ctx>,
    routine: &RoutineDef<'_>,
    cluster: Option<&sem_tree::Cluster>,
    context: &CodeGenContext<'ctx>,
) -> Result<AnyValueEnum<'ctx>, CodeGenError> {
    if fn_val.get_first_basic_block().is_some() {
        return Err(CodeGenError::SymbolAlreadyDefined(routine.name.to_owned()));
    }
    let define = || {
        routine.codegen(fn_val, cluster, context)?;
        if routine.parameters.is_empty() {
            define_value(routine.name, fn_val, context)
        } else {
            Ok(define_routine(fn_val, &routine.body.own_vars, context))
        }
    };
    let descriptor = define().inspect_err(|_| discard_body(fn_val, context))?;
    if cluster.is_some_and(|c| !c.operations.contains(routine.name)) {
        fn_val.set_linkage(Linkage::Internal);
        descriptor.set_linkage(Linkage::Internal);
    }
    Ok(fn_val.as_any_value_enum())
}

fn discard_body<'ctx>(function: FunctionValue<'ctx>, context: &CodeGenContext<'ctx>) {
    if function.get_first_basic_block().is_none() {
        return;
    }
    // Blocks can refer to one another in cycles. Let LLVM drop all their references
    // together while keeping the original declaration and its callers intact.
    let discarded = context
        .module
        .add_function("", function.get_type(), Some(Linkage::Private));
    while let Some(block) = function.get_first_basic_block() {
        block.remove_from_function().unwrap();
        discarded.append_existing_basic_block(block);
    }
    // SAFETY: The builder has been restored. Nothing outside this temporary function
    // refers to it, its blocks or their instructions.
    unsafe { discarded.delete() };
}

/// Define the record and entry that let `function`, the routine `name`, be used as a value. Any
/// module may use an exported routine, so its defining module always emits both.
fn define_value<'ctx>(
    name: &str,
    function: FunctionValue<'ctx>,
    context: &CodeGenContext<'ctx>,
) -> Result<GlobalValue<'ctx>, CodeGenError> {
    let symbol = function.get_name().to_string_lossy();
    let signature = &context.routines.borrow()[name].signature;
    let entry = emit_adapter(&format!("{symbol}.word"), function, signature, context)?;
    let record = routine_record(&symbol, context);
    define_record(record, entry, context);
    Ok(record)
}

/// The parts of a procedure or iterator that emitting its body reads.
pub(super) struct RoutineDef<'a> {
    pub(super) name: &'a str,
    /// Whether the function is the entry of a routine value, which takes its arguments as words.
    pub(super) word_args: bool,
    pub(super) parameters: &'a [sem_tree::Parameter],
    pub(super) has_operations: bool,
    pub(super) arg_list: &'a [sem_tree::Decl],
    pub(super) returns: &'a [sem_tree::TypeSpec],
    pub(super) signals: &'a [sem_tree::ExceptionSpec],
    pub(super) body: &'a sem_tree::RoutineBody,
}

impl RoutineDef<'_> {
    /// Emit the routine into `fn_val`, which must still be a declaration.
    pub(super) fn codegen<'ctx>(
        &self,
        fn_val: FunctionValue<'ctx>,
        cluster: Option<&sem_tree::Cluster>,
        context: &CodeGenContext<'ctx>,
    ) -> Result<(), CodeGenError> {
        let cluster_own_vars = cluster.map_or(&[][..], |cluster| &cluster.own_vars);
        let (slots, checked) = routine_storage(cluster_own_vars, self.body, context)?;
        let slots = if !self.parameters.is_empty()
            && (!self.body.own_vars.is_empty() || !cluster_own_vars.is_empty())
        {
            slots.max(1)
        } else {
            slots
        };
        let mut state = FunctionState::new(self.signals.to_vec());
        state.checked = checked;
        if cluster.is_some() {
            // Only the cluster's own variables are shared between its routines.
            let cluster_scope = context.function.borrow().scopes.last().unwrap().clone();
            state.scopes.insert(0, cluster_scope);
        }
        context.emit_function(fn_val, state, slots, || {
            self.codegen_body(fn_val, cluster, context)
        })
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
        // The formals come last, after the caller's outcome buffer and either an iterator's body
        // function and environment or an entry's instance.
        let leading = fn_val.count_params() as usize - params.clone().count();
        if !self.parameters.is_empty() {
            let inst = fn_val
                .get_nth_param(leading as u32 - 1)
                .unwrap()
                .into_pointer_value();
            if self.has_operations {
                super::instance::bind_operations(inst, context)?;
            }
            super::instance::bind(
                inst,
                self.name,
                self.parameters,
                cluster,
                &self.body.own_vars,
                context,
            )?;
        }
        if leading >= 3 {
            context.function.borrow_mut().yield_target = Some((
                fn_val.get_nth_param(1).unwrap().into_pointer_value(),
                fn_val.get_nth_param(2).unwrap().into_pointer_value(),
            ));
        }
        for ((name, decl), arg) in params.zip(fn_val.get_param_iter().skip(leading)) {
            let value = match &decl.abstract_typ {
                None if self.word_args => decode_word(arg.into_int_value(), &decl.typ, context)?,
                None => arg,
                // A `cvt` formal arrives as a cluster word, which the body sees as the rep.
                Some(sem_tree::TypeSpec::Cluster(_)) => {
                    decode_word(arg.into_int_value(), &decl.typ, context)?
                }
                Some(typ) => {
                    return Err(CodeGenError::BuildFailed(format!(
                        "formal '{name}' converts from {typ}, which is not a cluster type"
                    )));
                }
            };
            let var = context.build_entry_alloca(decl.typ.to_basic_type(context), name)?;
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
    declare_local(
        &proc.name,
        &proc.parameters,
        &proc.arg_list,
        Outputs::Returns(proc.returns.clone()),
        &proc.signals,
        context,
    )
}

fn declare_iterator<'ctx>(
    iter: &sem_tree::Iter,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    declare_local(
        &iter.name,
        &iter.parameters,
        &iter.arg_list,
        Outputs::Yields(iter.yields.clone()),
        &iter.signals,
        context,
    )
}

fn declare_local<'ctx>(
    name: &str,
    parameters: &crate::semantic::requirements::Parameters,
    args: &[sem_tree::Decl],
    outputs: Outputs,
    signals: &[sem_tree::ExceptionSpec],
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let leading: &[&str] = match outputs {
        Outputs::Returns(_) => &["out"],
        Outputs::Yields(_) => &["out", "body", "env"],
    };
    let signature = Signature {
        args: args
            .iter()
            .flat_map(|decl| decl.names.iter().map(|_| decl.outside_typ().clone()))
            .collect(),
        outputs,
        signals: signals.to_vec(),
    };
    let generic = !parameters.is_empty();
    let function = if generic {
        let ty = super::routine_value::entry_type(
            matches!(signature.outputs, Outputs::Yields(_)),
            signature.args.len(),
            context,
        );
        let formals: Vec<_> = parameters.iter().collect();
        let hash = crate::semantic::fingerprint::routine(
            name,
            &formals,
            &signature.value_type(),
            &parameters.required,
        );
        context.runtime_function(&format!("CLU_v1_generic_{name}${hash:016x}"), ty)?
    } else {
        declare_function(name, LinkTarget::Compiled, signature, context)?
    };
    let names = leading
        .iter()
        .copied()
        .chain(generic.then_some("inst"))
        .chain(
            args.iter()
                .flat_map(|decl| decl.names.iter().map(String::as_str)),
        );
    for (param, name) in function.get_param_iter().zip(names) {
        if param.get_name().is_empty() {
            param.set_name(name);
        }
    }
    Ok(function)
}

pub(super) fn signature_type<'ctx>(
    signature: &Signature,
    context: &CodeGenContext<'ctx>,
) -> FunctionType<'ctx> {
    let mut llvm_args: Vec<BasicTypeEnum> = Vec::new();
    if matches!(signature.outputs, Outputs::Yields(_)) {
        let ptr = context.context.ptr_type(AddressSpace::default());
        llvm_args.extend([BasicTypeEnum::from(ptr); 2]);
    }
    llvm_args.extend(signature.args.iter().map(|arg| arg.to_basic_type(context)));
    routine_type(&llvm_args, context)
}

pub(super) fn routine_symbol(name: &str, iterator: bool, fingerprint: u64) -> String {
    let base = if iterator {
        iter_symbol(name)
    } else {
        proc_symbol(name)
    };
    format!("{base}${fingerprint:016x}")
}

fn declare_function<'ctx>(
    name: &str,
    target: LinkTarget,
    signature: Signature,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    let mut routines = context.routines.borrow_mut();
    if let Some(previous) = routines.get(name) {
        if previous.signature == signature && previous.target == target {
            return Ok(previous.function);
        }
        return Err(CodeGenError::SymbolAlreadyDefined(name.to_owned()));
    }
    let fn_type = signature_type(&signature, context);
    let function = match target {
        LinkTarget::Compiled => {
            let hash =
                crate::semantic::fingerprint::routine(name, &[], &signature.value_type(), &[]);
            let symbol =
                routine_symbol(name, matches!(signature.outputs, Outputs::Yields(_)), hash);
            if context.module.get_function(&symbol).is_some() {
                return Err(CodeGenError::SymbolAlreadyDefined(name.to_owned()));
            }
            context
                .module
                .add_function(&symbol, fn_type, Some(Linkage::External))
        }
        LinkTarget::Runtime(symbol) => {
            let function = context.runtime_function(symbol, fn_type)?;
            super::builtin::extend_byte_args(function, context);
            function
        }
    };
    routines.insert(
        name.to_owned(),
        super::DeclaredRoutine {
            signature,
            target,
            function,
        },
    );
    Ok(function)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::sem_tree::{Expression, Primary, Statement, TopLevelItem, TypeSpec};
    use crate::testing::utils::{analyze_str, snapshot_codegen_context};
    use std::sync::Arc;

    #[test]
    fn runtime_procedure_identity_uses_the_link_target() {
        use crate::codegen::routine_value::named_record;

        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "aliases");
        let signature = Signature {
            args: vec![],
            outputs: Outputs::Returns(vec![TypeSpec::Date]),
            signals: vec![],
        };
        let target = LinkTarget::Runtime("CLU_RT_now_utc");
        declare_function("clock", LinkTarget::Compiled, signature.clone(), &context).unwrap();
        declare_function("proc_clock", target, signature.clone(), &context).unwrap();
        declare_function("alias", target, signature, &context).unwrap();

        let compiled = named_record("clock", &context).unwrap();
        let runtime = named_record("proc_clock", &context).unwrap();
        assert_ne!(compiled, runtime);
        assert_eq!(runtime, named_record("alias", &context).unwrap());
        context.module.verify().unwrap();
    }

    #[test]
    fn parameterized_definitions_have_no_ordinary_entry_point() {
        for (src, name) in [
            ("start_up = proc [n: int] () end start_up", "start_up"),
            (
                "box = cluster [t: type] is items
                    rep = t
                    own saved: t
                    items = iter (v: cvt) yields (t) yield (v) end items
                 end box",
                "box$items",
            ),
        ] {
            let (module, _) = analyze_str(src);
            let llvm = inkwell::context::Context::create();
            let context = snapshot_codegen_context(&llvm, "local");
            let module = module.unwrap();
            module.codegen(&context).unwrap();
            context.module.verify().unwrap();
            assert!(!context.routines.borrow().contains_key(name));
            assert!(context.module.get_functions().all(|f| {
                let symbol = f.get_name().to_string_lossy();
                !symbol.starts_with(&proc_symbol(name)) && !symbol.starts_with(&iter_symbol(name))
            }));
            assert!(context.module.get_functions().any(|f| {
                f.get_name()
                    .to_bytes()
                    .starts_with(format!("CLU_v1_generic_{name}$").as_bytes())
            }));
        }
    }

    #[test]
    fn a_captured_clock_and_a_later_local_definition_have_separate_targets() {
        use crate::semantic::library::Library;
        use crate::testing::utils::{analyze_with_library, register_equate_file_str};

        let mut library = Library::new();
        register_equate_file_str(&mut library, "saved = now").unwrap();
        let module = analyze_with_library(
            "now = proc () returns (int) return (42) end now
             both = proc () returns (date, int) return (saved(), now()) end both",
            "local",
            &mut library,
        )
        .unwrap();
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "local");
        module.codegen(&context).unwrap();
        context.module.verify().unwrap();
        assert!(context.module.get_function("CLU_RT_now").is_some());
        assert!(
            context.routines.borrow()["now"]
                .function
                .get_name()
                .to_bytes()
                .starts_with(b"CLU_v1_proc_now$")
        );
    }

    #[test]
    fn local_iterators_are_declared_before_the_first_body() {
        let (module, _) = analyze_str(
            "first = proc () end first
             tick = iter () end tick
             bag = cluster is elements
                 rep = string
                 elements = iter (b: cvt) yields (cvt) signals (wide(int, cvt)) end elements
             end bag",
        );
        let module = module.unwrap();
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "local");
        module.components[0]
            .procedures()
            .next()
            .unwrap()
            .codegen(&context)
            .unwrap();
        assert_eq!(
            module.codegen(&context).unwrap_err(),
            CodeGenError::SymbolAlreadyDefined("first".into())
        );
        for name in ["tick", "bag$elements"] {
            let function = context.routines.borrow()[name].function;
            assert_eq!(function.count_basic_blocks(), 0);
        }
        let bag = TypeSpec::Cluster(Arc::new("bag".to_owned().into()));
        let routines = context.routines.borrow();
        let elements = &routines["bag$elements"].signature;
        assert_eq!(elements.args, std::slice::from_ref(&bag));
        assert_eq!(elements.outputs, Outputs::Yields(vec![bag.clone()]));
        assert_eq!(elements.signals[0].types, [TypeSpec::Int, bag]);
    }

    #[test]
    fn external_iterators_check_the_signature_before_any_body_exists() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "external");
        let mut module = analyze_str("caller = proc () end caller").0.unwrap();
        let prototype = sem_tree::Prototype {
            target: LinkTarget::Compiled,
            name: "bag$elements".into(),
            signature: Signature {
                args: vec![TypeSpec::Cluster(Arc::new("bag".to_owned().into()))],
                outputs: Outputs::Yields(vec![TypeSpec::Int]),
                signals: vec![sem_tree::ExceptionSpec {
                    name: "wide".into(),
                    types: vec![TypeSpec::String, TypeSpec::Bool],
                }],
            },
        };
        let mut tick = sem_tree::Prototype {
            target: LinkTarget::Compiled,
            name: "tick".into(),
            signature: Signature {
                args: vec![],
                outputs: Outputs::Yields(vec![]),
                signals: vec![],
            },
        };
        module.external_prototypes = vec![prototype.clone(), tick.clone()];
        module.codegen(&context).unwrap();
        module.components.clear();
        let function = context.routines.borrow()["bag$elements"].function;
        assert_eq!(
            function.get_type().print_to_string().to_string(),
            "i32 (ptr, ptr, ptr, i64)"
        );
        assert_eq!(context.routines.borrow()["tick"].function.count_params(), 3);
        tick.signature.outputs = Outputs::Returns(vec![]);
        module.external_prototypes = vec![tick];
        assert_eq!(
            module.codegen(&context).unwrap_err(),
            CodeGenError::SymbolAlreadyDefined("tick".into())
        );
        assert!(
            context
                .module
                .get_functions()
                .all(|f| !f.get_name().to_bytes().starts_with(b"CLU_v1_proc_tick$"))
        );

        let mut wrong_yield = prototype.clone();
        wrong_yield.signature.outputs = Outputs::Yields(vec![TypeSpec::String]);
        let mut wrong_signal = prototype.clone();
        wrong_signal.signature.signals[0].types.reverse();
        let mut renamed_signal = prototype.clone();
        renamed_signal.signature.signals[0].name = "other".into();
        let mut wrong_arg = prototype;
        wrong_arg.signature.args[0] = TypeSpec::Cluster(Arc::new("other".to_owned().into()));
        for conflict in [wrong_yield, wrong_signal, renamed_signal, wrong_arg] {
            module.external_prototypes = vec![conflict];
            assert_eq!(
                module.codegen(&context).unwrap_err(),
                CodeGenError::SymbolAlreadyDefined("bag$elements".into())
            );
        }
        let (definition, _) = analyze_str(
            "bag = cluster is elements
                 rep = string
                 elements = iter (b: cvt) yields (int) signals (wide(string, bool)) end elements
             end bag",
        );
        definition.unwrap().codegen(&context).unwrap();
        assert!(function.get_first_basic_block().is_some());
        // `caller` and `bag$elements` each have an adapter too.
        assert_eq!(context.module.get_functions().count(), 5);
        context.module.verify().unwrap();
    }

    #[test]
    fn failed_procedure_can_be_retried_on_the_same_declaration() {
        use inkwell::values::BasicValue;

        // Taking target as a value defers lookup until after the loop has been emitted.
        let (module, _) = analyze_str(
            "choose = proc (again: bool) returns (proctype ())
                 while again do again := false end
                 return (target)
             end choose
             target = proc () end target
             caller = proc () returns (proctype ()) return (choose(true)) end caller",
        );
        let module = module.unwrap();
        let [
            TopLevelItem::Procedure(choose),
            TopLevelItem::Procedure(target),
            TopLevelItem::Procedure(caller),
        ] = module.components.as_slice()
        else {
            unreachable!()
        };
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "retry");
        let declaration = declare_procedure(choose, &context).unwrap();
        caller.codegen(&context).unwrap();
        let pointer = declaration.as_global_value().as_pointer_value();
        let call = pointer.get_first_use().unwrap();

        assert_eq!(
            choose.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("target".into())
        );
        assert_eq!(declaration.count_basic_blocks(), 0);
        assert_eq!(pointer.get_first_use(), Some(call));
        context.module.verify().unwrap();

        target.codegen(&context).unwrap();
        assert_eq!(
            choose.codegen(&context).unwrap(),
            declaration.as_any_value_enum()
        );
        context.module.verify().unwrap();

        let defined = context.get_ir();
        assert_eq!(
            choose.codegen(&context).unwrap_err(),
            CodeGenError::SymbolAlreadyDefined("choose".into())
        );
        assert_eq!(context.get_ir(), defined);
    }

    #[test]
    fn failed_procedure_restores_scopes_for_the_next_procedure() {
        let mut module = analyze_str(
            "bad = proc (arg: int) returns (int)
                 leaked: int := arg
                 return (leaked)
             end bad
             good = proc () returns (int) return (0) end good",
        )
        .0
        .unwrap();
        // Introduce the missing name after analysis so the failure happens in codegen.
        let TopLevelItem::Procedure(bad) = &mut module.components[0] else {
            unreachable!()
        };
        let Statement::Return(values) = bad.body.statements.last_mut().unwrap() else {
            unreachable!()
        };
        values[0].exp = Expression::Primary(Primary::Identifier("missing".into()));

        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "test");
        let existing = context
            .module
            .add_global(llvm.i64_type(), None, "existing")
            .as_pointer_value();
        context
            .add_symbol("existing", existing, &TypeSpec::Int)
            .unwrap();
        assert_eq!(
            module.codegen(&context).unwrap_err(),
            CodeGenError::SymbolNotFoundInScope("missing".into())
        );
        assert_eq!(context.function.borrow().scopes.len(), 1);
        assert!(context.get_symbol("arg").is_none());
        assert!(context.get_symbol("leaked").is_none());
        assert_eq!(context.get_symbol("existing"), Some(existing));

        let good = module.components[1].procedures().next().unwrap();
        good.codegen(&context).unwrap();
        let function = context.routines.borrow()["good"].function;
        assert!(function.count_basic_blocks() > 0);
        assert!(function.verify(true));
        assert_eq!(context.get_symbol("existing"), Some(existing));
    }

    #[test]
    fn private_generic_operations_keep_their_entry_and_definition_local() {
        let (module, _) = analyze_str(
            "box = cluster [t: type] is get
                 rep = t
                 get = proc (b: cvt) returns (t) return (unwrap(b)) end get
                 unwrap = proc (x: t) returns (t) return (x) end unwrap
             end box",
        );
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "visibility");
        module.unwrap().codegen(&context).unwrap();
        context.module.verify().unwrap();
        let entry = context
            .module
            .get_functions()
            .find(|f| {
                f.get_name()
                    .to_bytes()
                    .starts_with(b"CLU_v1_generic_box$unwrap$")
            })
            .unwrap();
        let symbol = format!("{}.definition", entry.get_name().to_string_lossy());
        let definition = context.module.get_global(&symbol).unwrap();
        assert_eq!(entry.get_linkage(), Linkage::Internal);
        assert_eq!(definition.get_linkage(), Linkage::Internal);
    }

    #[test]
    fn conflicting_reference_globals_leave_the_context_unchanged() {
        let llvm = inkwell::context::Context::create();
        let mut module = analyze_str("first = proc () end first").0.unwrap();
        module.external_prototypes.push(sem_tree::Prototype {
            target: LinkTarget::Compiled,
            name: "answer".into(),
            signature: Signature {
                args: vec![],
                outputs: Outputs::Returns(vec![]),
                signals: vec![],
            },
        });
        for name in ["llvm.used", "CLU_v1_references"] {
            let context = snapshot_codegen_context(&llvm, "conflict");
            let foreign = context.module.add_global(llvm.i8_type(), None, name);
            let before = context.get_ir();
            assert_eq!(
                module.codegen(&context).unwrap_err(),
                CodeGenError::SymbolAlreadyDefined(name.into())
            );
            assert_eq!(context.get_ir(), before);
            assert!(context.routines.borrow().is_empty());
            foreign.set_name("foreign");
            module.codegen(&context).unwrap();
            context.module.verify().unwrap();
        }
    }

    #[test]
    fn reused_context_keeps_both_modules_external_references() {
        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "reused");
        let emit = |name: &str, external: &str| {
            let mut module = analyze_str(&format!("{name} = proc () end {name}"))
                .0
                .unwrap();
            module.external_prototypes.push(sem_tree::Prototype {
                target: LinkTarget::Compiled,
                name: external.into(),
                signature: Signature {
                    args: vec![],
                    outputs: Outputs::Returns(vec![]),
                    signals: vec![],
                },
            });
            module.codegen(&context).unwrap();
            context.module.verify().unwrap();
        };
        emit("first", "answer");
        let first = context.module.get_global("CLU_v1_references").unwrap();
        let used = context.module.get_global("llvm.used").unwrap();
        emit("second", "other");
        let second = context.module.get_global("CLU_v1_references").unwrap();
        let ptr = llvm.ptr_type(AddressSpace::default());
        let routine = |name: &str| {
            context.routines.borrow()[name]
                .function
                .as_global_value()
                .as_pointer_value()
        };
        assert_eq!(
            used.get_initializer(),
            Some(ptr.const_array(&[second.as_pointer_value()]).into())
        );
        assert_eq!(
            second.get_initializer(),
            Some(
                ptr.const_array(&[routine("other"), first.as_pointer_value()])
                    .into()
            )
        );
        assert_eq!(
            first.get_initializer(),
            Some(ptr.const_array(&[routine("answer")]).into())
        );
    }

    #[test]
    fn duplicate_top_level_names_leave_a_reused_context_unchanged() {
        use crate::semantic::library::Library;
        use crate::testing::utils::analyze_with_library;

        let llvm = inkwell::context::Context::create();
        let context = snapshot_codegen_context(&llvm, "reused");
        let mut lib = Library::new();
        let initial = analyze_with_library(
            "box = cluster is make
                 rep = int
                 make = proc (n: int) returns (cvt) return (n) end make
             end box",
            "initial.clu",
            &mut lib,
        )
        .unwrap();
        initial.codegen(&context).unwrap();
        let before = context.get_ir();

        let mut conflicting = analyze_str(
            "first = proc () end first
             box = cluster is size
                 rep = string
                 size = proc (b: cvt) returns (int) return (string$size(b)) end size
             end box",
        )
        .0
        .unwrap();
        conflicting.external_prototypes.push(sem_tree::Prototype {
            target: LinkTarget::Compiled,
            name: "helper".into(),
            signature: Signature {
                args: vec![],
                outputs: Outputs::Returns(vec![TypeSpec::Bool]),
                signals: vec![],
            },
        });
        let mut duplicate = conflicting.clone();
        duplicate.components[1] = duplicate.components[0].clone();
        for (module, name) in [(conflicting, "box"), (duplicate, "first")] {
            assert_eq!(
                module.codegen(&context).unwrap_err(),
                CodeGenError::SymbolAlreadyDefined(name.into())
            );
            assert_eq!(context.get_ir(), before);
            assert_eq!(context.routines.borrow().len(), 1);
        }

        let subsequent = analyze_with_library(
            "helper = proc () returns (int) return (5) end helper
             first = proc () returns (box) return (box$make(helper())) end first",
            "subsequent.clu",
            &mut lib,
        )
        .unwrap();
        subsequent.codegen(&context).unwrap();
        context.module.verify().unwrap();
    }
}
