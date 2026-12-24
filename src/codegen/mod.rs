//! Structures and traits for generating LLVM IR from the semantic tree.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::data_layout::DataLayout;
use inkwell::module::{Linkage, Module};
use inkwell::targets::{TargetMachine, TargetTriple};
use inkwell::types::{BasicTypeEnum, FunctionType};
use inkwell::values::{
    AnyValue, AnyValueEnum, BasicMetadataValueEnum, BasicValue, BasicValueEnum, FunctionValue,
    PointerValue,
};

use crate::semantic::analyzer::{Outputs, Signature};
use crate::semantic::builtins::ResolvedOp;
use crate::semantic::sem_tree;

use self::typespec::LLVMTypes;

mod any;
mod bool_ops;
mod builtin;
mod builtin_value;
mod char_ops;
mod error;
pub use error::CodeGenError;
mod expression;
mod for_loop;
mod instance;
mod int_ops;
mod main_shim;
mod module;
mod null_ops;
mod outcome;
mod real_ops;
mod record;
mod record_ops;
mod routine;
mod routine_value;
mod statement;
mod tagged_union;
mod typespec;

mod inkwell_utils;

/// Generate a call to a CLU procedure. When `expected_results` is `Some(count)`, check that the
/// procedure returns `count` values and load each one from its outcome buffer slot.
fn codegen_call<'ctx>(
    target: &sem_tree::Primary,
    args: &[sem_tree::TypedExpression],
    expected_results: Option<usize>,
    context: &CodeGenContext<'ctx>,
) -> Result<Vec<BasicValueEnum<'ctx>>, CodeGenError> {
    let signature = context.proc_signature(target)?;
    let results = signature.results;
    if let Some(expected) = expected_results {
        if results.len() != expected {
            let label = match target {
                sem_tree::Primary::Identifier(name) => name,
                _ => "procedure value",
            };
            return Err(CodeGenError::BuildFailed(format!(
                "{label} returns {} results, expected {expected}",
                results.len()
            )));
        }
    }
    let (func, inst) = match target {
        sem_tree::Primary::Identifier(name) => (lookup_function(name, context)?.into(), None),
        sem_tree::Primary::Indirect(value) => {
            let (callee, inst) = indirect_target(value, args, context)?;
            (callee, Some(inst))
        }
        _ => return Err(CodeGenError::UnsupportedType),
    };
    let arg_vals = codegen_args(args, inst, context)?;

    let buffer = outcome::call_routine(func, &arg_vals, &signature.signals, context)?;
    if expected_results.is_none() {
        return Ok(Vec::new());
    }
    load_results(buffer, &results, context)
}

fn load_results<'ctx>(
    buffer: PointerValue<'ctx>,
    results: &[sem_tree::TypeSpec],
    context: &CodeGenContext<'ctx>,
) -> Result<Vec<BasicValueEnum<'ctx>>, CodeGenError> {
    // The routine's buffer was sized from these results, so every slot index fits a u32.
    results
        .iter()
        .zip(0u32..)
        .map(|(typ, slot)| outcome::load_slot(buffer, slot, typ, "result", context))
        .collect()
}

/// Evaluate a call's arguments from left to right. A call through a routine value passes `inst`
/// first and then every argument as a word.
fn codegen_args<'ctx>(
    args: &[sem_tree::TypedExpression],
    inst: Option<PointerValue<'ctx>>,
    context: &CodeGenContext<'ctx>,
) -> Result<Vec<BasicMetadataValueEnum<'ctx>>, CodeGenError> {
    let mut values: Vec<_> = inst.into_iter().map(Into::into).collect();
    for (arg, value) in args.iter().zip(any::evaluate_all(args, context)?) {
        let mut value = value.as_any_value_enum();
        if inst.is_some() {
            value = builtin::encode_word(value, &arg.typ, context)?;
        }
        values.push(to_call_arg(value)?);
    }
    Ok(values)
}

/// Evaluate the routine value that a call with `args` targets, returning what to call and the
/// instance to pass it.
fn indirect_target<'ctx>(
    value: &sem_tree::TypedExpression,
    args: &[sem_tree::TypedExpression],
    context: &CodeGenContext<'ctx>,
) -> Result<(outcome::Callee<'ctx>, PointerValue<'ctx>), CodeGenError> {
    let formals = match &value.typ {
        sem_tree::TypeSpec::Procedure(typ) | sem_tree::TypeSpec::Iterator(typ) => &typ.args,
        _ => return Err(CodeGenError::UnsupportedType),
    };
    if builtin::actual_expression_type(value, context)? != value.typ {
        return Err(CodeGenError::BuildFailed(
            "indirect call target does not match its signature".into(),
        ));
    }
    if args.len() != formals.len() {
        return Err(CodeGenError::BuildFailed(
            "wrong number of indirect call arguments".into(),
        ));
    }
    for (arg, expected) in args.iter().zip(formals) {
        if &arg.typ != expected || &builtin::actual_expression_type(arg, context)? != expected {
            return Err(CodeGenError::BuildFailed(format!(
                "indirect call argument does not match {expected}"
            )));
        }
    }
    // A direct call passes the target's descriptor to libcluck, where a call through a value
    // would pass the instance that holds it.
    if let sem_tree::Expression::Primary(sem_tree::Primary::Force(target)) = &value.exp {
        let force = context.runtime_function(
            "CLU_RT_force",
            routine_value::entry_type(false, args.len(), context),
        )?;
        return Ok((force.into(), instance::type_descriptor(target, context)?));
    }
    let AnyValueEnum::PointerValue(pointer) = value.codegen(context)? else {
        return Err(CodeGenError::UnsupportedType);
    };
    routine_value::load_callee(pointer, &value.typ, context)
}

/// The symbol prefix of a CLU procedure. The lexer lowercases every identifier, so the uppercase prefix
/// keeps a proc such as `pow` from replacing the C library function of that name.
///
/// The symbols of compiled routines, built-in operation values and libcluck's `CLU_RT_init_v1`
/// all name the ABI version, so objects built for different versions fail to link. Change them
/// together (see "Compatibility" in `cluck_internals/type-parameters.md`).
pub(crate) fn proc_symbol(name: &str) -> String {
    format!("CLU_v1_proc_{name}")
}

/// The symbol prefix of a compiled CLU iterator. Its prefix differs from a procedure's, so a caller that
/// mistakes one for the other fails to link instead of calling a function of the wrong type.
pub(crate) fn iter_symbol(name: &str) -> String {
    format!("CLU_v1_iter_{name}")
}

/// Find the function declared for a procedure or iterator.
fn lookup_function<'ctx>(
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    context
        .routines
        .borrow()
        .get(name)
        .map(|routine| routine.function)
        .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.to_owned()))
}

/// Convert a generated value into a call argument.
fn to_call_arg(value: AnyValueEnum<'_>) -> Result<BasicMetadataValueEnum<'_>, CodeGenError> {
    BasicMetadataValueEnum::try_from(value).map_err(|_| {
        CodeGenError::BuildFailed("Failed to transform into a basic llvm type.".to_owned())
    })
}

/// A variable's storage location and its CLU type, kept together since they are always
/// pushed/popped/looked-up in lockstep for a given scope.
#[derive(Debug, Clone)]
struct Symbol<'ctx> {
    ptr: PointerValue<'ctx>,
    typ: sem_tree::TypeSpec,
    assignment: Assignment<'ctx>,
}

#[derive(Debug, Clone, Copy)]
enum Assignment<'ctx> {
    Tracked(PointerValue<'ctx>),
    /// Only reads proved safe by semantic analysis may omit the bit.
    Elided,
    /// The caller of `add_symbol` supplies initialized storage.
    CallerProvided,
}

impl<'ctx> Symbol<'ctx> {
    fn load(
        &self,
        name: &str,
        context: &CodeGenContext<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
        Ok(context
            .builder
            .build_load(self.typ.to_basic_type(context), self.ptr, name)?)
    }

    fn load_checked(
        &self,
        name: &str,
        context: &CodeGenContext<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
        let Assignment::Tracked(bit) = self.assignment else {
            return Err(CodeGenError::BuildFailed(format!(
                "missing assignment bit for '{name}'"
            )));
        };
        let assigned = context
            .builder
            .build_load(context.context.bool_type(), bit, "assigned")?
            .into_int_value();
        outcome::require_initialized(context, assigned)?;
        self.load(name, context)
    }

    fn store(
        &self,
        value: BasicValueEnum<'ctx>,
        context: &CodeGenContext<'ctx>,
    ) -> Result<(), CodeGenError> {
        context.builder.build_store(self.ptr, value)?;
        if let Assignment::Tracked(bit) = self.assignment {
            context
                .builder
                .build_store(bit, context.context.bool_type().const_all_ones())?;
        }
        Ok(())
    }
}

impl sem_tree::RoutineType {
    /// The most values any one of the procedure's exceptions carries.
    fn max_signal_values(&self) -> usize {
        self.signals
            .iter()
            .map(|exception| exception.types.len())
            .max()
            .unwrap_or(0)
    }
}

/// The blocks that `break` and `continue` branch to inside one enclosing loop.
#[derive(Debug, Clone, Copy)]
pub struct LoopTargets<'ctx> {
    /// Where `continue` goes: the block that re-evaluates the loop condition.
    pub continue_block: BasicBlock<'ctx>,
    /// Where `break` goes: the first block after the loop.
    pub break_block: BasicBlock<'ctx>,
}

/// How a handler binds an exception's payload before branching to its body.
#[derive(Debug, Clone)]
pub(super) enum HandlerBinding<'ctx> {
    Values(Vec<(PointerValue<'ctx>, sem_tree::TypeSpec)>),
    Name(PointerValue<'ctx>),
    Ignore,
}

/// A `when` or `others` handler's target block and variable binding.
#[derive(Debug, Clone)]
pub(super) struct HandlerTarget<'ctx> {
    pub(super) binding: HandlerBinding<'ctx>,
    pub(super) body_block: BasicBlock<'ctx>,
}

/// A `when` handler's matched names and target.
#[derive(Debug, Clone)]
pub(super) struct WhenTarget<'ctx> {
    pub(super) names: Vec<String>,
    pub(super) target: HandlerTarget<'ctx>,
}

/// The `when` and `others` handlers attached to one enclosing `except` statement.
#[derive(Debug, Clone)]
pub(super) struct HandlerFrame<'ctx> {
    pub(super) handlers: Vec<WhenTarget<'ctx>>,
    pub(super) others: Option<HandlerTarget<'ctx>>,
}

#[derive(Debug)]
struct FunctionState<'ctx> {
    scopes: Vec<HashMap<String, Symbol<'ctx>>>,
    checked: HashSet<String>,
    yield_target: Option<(PointerValue<'ctx>, PointerValue<'ctx>)>,
    for_body: Option<for_loop::BodyState<'ctx>>,
    loops: Vec<LoopTargets<'ctx>>,
    handlers: Vec<HandlerFrame<'ctx>>,
    /// Scratch space for calls made by this function.
    outcome_buffer: Option<PointerValue<'ctx>>,
    /// The CLU routine's declared exceptions, sorted by name to number its statuses.
    routine_signals: Vec<sem_tree::ExceptionSpec>,
}

impl FunctionState<'_> {
    fn new(routine_signals: Vec<sem_tree::ExceptionSpec>) -> Self {
        Self {
            scopes: vec![HashMap::new()],
            checked: HashSet::new(),
            yield_target: None,
            for_body: None,
            loops: vec![],
            handlers: vec![],
            outcome_buffer: None,
            routine_signals,
        }
    }
}

#[derive(Debug)]
struct DeclaredRoutine<'ctx> {
    signature: Signature,
    target: sem_tree::LinkTarget,
    function: FunctionValue<'ctx>,
}

#[derive(Debug)]
pub struct CodeGenContext<'ctx> {
    pub context: &'ctx Context,
    pub builder: Builder<'ctx>,
    pub module: Module<'ctx>,
    function: RefCell<FunctionState<'ctx>>,
    /// Keyed by `Callee::key` for both direct calls and routine values.
    routines: RefCell<HashMap<String, DeclaredRoutine<'ctx>>>,
    /// The helper function emitted for each record or struct operation the module uses.
    helpers: RefCell<HashMap<record_ops::HelperKey, (ResolvedOp, FunctionValue<'ctx>)>>,

    ctr: Cell<usize>,
}

impl<'ctx> CodeGenContext<'ctx> {
    /// Create a code generation context for a named module that will be compiled for `target`.
    pub fn new(context: &'ctx Context, mod_name: &str, target: &TargetMachine) -> Self {
        let layout = target.get_target_data().get_data_layout();
        Self::with_layout(context, mod_name, &target.get_triple(), &layout)
    }

    /// Create a code generation context for a named module with an explicit triple and data
    /// layout.
    pub fn with_layout(
        context: &'ctx Context,
        mod_name: &str,
        triple: &TargetTriple,
        layout: &DataLayout,
    ) -> Self {
        let builder = context.create_builder();
        let module = context.create_module(mod_name);
        // The IR builder takes type sizes and alignments from the module's data layout, so it
        // must match the target before any code is generated.
        module.set_triple(triple);
        module.set_data_layout(layout);
        Self {
            context,
            builder,
            module,
            function: RefCell::new(FunctionState::new(vec![])),
            routines: RefCell::new(HashMap::new()),
            helpers: RefCell::new(HashMap::new()),
            ctr: Cell::new(0),
        }
    }

    /// Return the module's LLVM IR as a string.
    pub fn get_ir(&self) -> String {
        self.module.print_to_string().to_string()
    }

    /// Generate a unique name with the given stem.
    pub fn get_name(&self, stem: &str) -> String {
        // use a dot to make sure it doesn't conflict with any user defined names
        let name = format!("{}.{}", stem, self.ctr.get());
        self.ctr.set(self.ctr.get() + 1);
        name
    }

    /// The block the builder is emitting into.
    pub fn current_block(&self) -> Result<BasicBlock<'ctx>, CodeGenError> {
        self.builder
            .get_insert_block()
            .ok_or_else(|| CodeGenError::BuildFailed("builder has no insert block".to_owned()))
    }

    /// The function the builder is emitting into.
    pub fn current_function(&self) -> Result<FunctionValue<'ctx>, CodeGenError> {
        self.current_block()?
            .get_parent()
            .ok_or_else(|| CodeGenError::BuildFailed("builder has no function".to_owned()))
    }

    /// Allocate stack storage for a local variable in the current function's entry block.
    ///
    /// Keeping every `alloca` in the entry block means a declaration inside a loop body reuses
    /// one stack slot instead of allocating a new one on every iteration. When the builder is
    /// already in the entry block the slot is emitted in place, so straight-line code keeps its
    /// natural instruction order.
    pub fn build_entry_alloca(
        &self,
        typ: BasicTypeEnum<'ctx>,
        name: &str,
    ) -> Result<PointerValue<'ctx>, CodeGenError> {
        let current = self.current_block()?;
        let entry = current
            .get_parent()
            .and_then(|function| function.get_first_basic_block())
            .ok_or_else(|| CodeGenError::BuildFailed("function has no entry block".to_owned()))?;
        if current == entry {
            return Ok(self.builder.build_alloca(typ, name)?);
        }

        // The entry block has already branched away, so insert before its terminator.
        let entry_builder = self.context.create_builder();
        match entry.get_terminator() {
            Some(terminator) => entry_builder.position_before(&terminator),
            None => entry_builder.position_at_end(entry),
        }
        Ok(entry_builder.build_alloca(typ, name)?)
    }

    /// Emit `body` inside a new variable scope, which is popped whether or not `body` succeeds.
    pub fn with_scope<T>(
        &self,
        body: impl FnOnce() -> Result<T, CodeGenError>,
    ) -> Result<T, CodeGenError> {
        self.function.borrow_mut().scopes.push(HashMap::new());
        let result = body();
        self.function.borrow_mut().scopes.pop();
        result
    }

    /// Emit `body` as the innermost loop, where `break` and `continue` branch to `targets`. The
    /// loop is left whether or not `body` succeeds.
    pub fn with_loop<T>(
        &self,
        targets: LoopTargets<'ctx>,
        body: impl FnOnce() -> Result<T, CodeGenError>,
    ) -> Result<T, CodeGenError> {
        self.function.borrow_mut().loops.push(targets);
        let result = body();
        self.function.borrow_mut().loops.pop();
        result
    }

    /// Return the branch targets of the innermost enclosing loop, if any.
    pub fn innermost_loop(&self) -> Option<LoopTargets<'ctx>> {
        self.function.borrow().loops.last().copied()
    }

    /// Emit `body` inside an `except` statement's handler frame, popping it whether or not
    /// `body` succeeds.
    pub(super) fn with_handlers<T>(
        &self,
        frame: HandlerFrame<'ctx>,
        body: impl FnOnce() -> Result<T, CodeGenError>,
    ) -> Result<T, CodeGenError> {
        self.function.borrow_mut().handlers.push(frame);
        let result = body();
        self.function.borrow_mut().handlers.pop();
        result
    }

    /// Find the innermost enclosing handler for `name`, if any. Within a frame, a `when` naming
    /// `name` wins over `others`.
    pub(super) fn resolve_handler(&self, name: &str) -> Option<HandlerTarget<'ctx>> {
        self.function
            .borrow()
            .handlers
            .iter()
            .rev()
            .find_map(|frame| {
                frame
                    .handlers
                    .iter()
                    .find(|handler| handler.names.iter().any(|n| n == name))
                    .map(|handler| handler.target.clone())
                    .or_else(|| frame.others.clone())
            })
    }

    fn iterator_signature(
        &self,
        iterator: &sem_tree::IteratorTarget,
    ) -> Result<Signature, CodeGenError> {
        match iterator {
            sem_tree::IteratorTarget::Indirect(target) => {
                let sem_tree::TypeSpec::Iterator(it) = &target.typ else {
                    return Err(CodeGenError::UnsupportedType);
                };
                Ok(Signature {
                    args: it.args.clone(),
                    outputs: Outputs::Yields(it.results.clone()),
                    signals: it.signals.clone(),
                })
            }
            sem_tree::IteratorTarget::Routine(name) => self
                .routines
                .borrow()
                .get(name)
                .map(|routine| routine.signature.clone())
                .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.to_owned())),
            sem_tree::IteratorTarget::Builtin(op) => builtin_value::iterator_signature(op),
        }
    }

    fn recorded_signature(&self, name: &str) -> Option<sem_tree::RoutineType> {
        let routines = self.routines.borrow();
        let signature = &routines.get(name)?.signature;
        matches!(signature.outputs, Outputs::Returns(_)).then(|| signature.routine_type())
    }

    /// The signature of the procedure that a call targets.
    fn proc_signature(
        &self,
        target: &sem_tree::Primary,
    ) -> Result<sem_tree::RoutineType, CodeGenError> {
        match target {
            sem_tree::Primary::Identifier(name) => self
                .recorded_signature(name)
                .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.clone())),
            sem_tree::Primary::Indirect(value) => {
                let sem_tree::TypeSpec::Procedure(proc) = &value.typ else {
                    return Err(CodeGenError::UnsupportedType);
                };
                Ok(proc.as_ref().clone())
            }
            _ => Err(CodeGenError::UnsupportedType),
        }
    }

    /// The outcome buffer of the routine being emitted, if any.
    fn optional_outcome_buffer(&self) -> Option<PointerValue<'ctx>> {
        self.function.borrow().outcome_buffer
    }

    /// The outcome buffer of the routine being emitted.
    fn outcome_buffer(&self) -> Result<PointerValue<'ctx>, CodeGenError> {
        self.optional_outcome_buffer().ok_or_else(|| {
            CodeGenError::BuildFailed("a call was emitted outside a sized routine".to_owned())
        })
    }

    /// The helper function already emitted for `op`, if any.
    fn helper(&self, op: &ResolvedOp) -> Option<FunctionValue<'ctx>> {
        self.helpers
            .borrow()
            .get(&record_ops::helper_key(op))
            .map(|&(_, function)| function)
    }

    /// Emit and verify a function, restoring the enclosing function on every exit.
    fn emit_function(
        &self,
        function: FunctionValue<'ctx>,
        state: FunctionState<'ctx>,
        slots: u32,
        body: impl FnOnce() -> Result<(), CodeGenError>,
    ) -> Result<(), CodeGenError> {
        let saved_block = self.builder.get_insert_block();
        // Inkwell exposes the block but not the instruction under the cursor. A
        // temporary instruction captures a public caller's position_before as well.
        let next = if saved_block.is_some() {
            let marker = self.builder.build_unreachable()?;
            let next = marker.get_next_instruction();
            marker.erase_from_basic_block();
            next
        } else {
            None
        };
        let entry = self.context.append_basic_block(function, "entry");
        self.builder.position_at_end(entry);
        let saved = self.function.replace(state);
        let result = (|| {
            if slots > 0 {
                let buffer_type = self.context.i64_type().array_type(slots);
                let buffer = self.builder.build_alloca(buffer_type, "buffer")?;
                self.function.borrow_mut().outcome_buffer = Some(buffer);
            }
            body()?;
            if !function.verify(true) {
                return Err(CodeGenError::VerificationFailed);
            }
            Ok(())
        })();
        self.function.replace(saved);
        match (saved_block, next) {
            (_, Some(instruction)) => self.builder.position_before(&instruction),
            (Some(block), None) => self.builder.position_at_end(block),
            (None, None) => self.builder.clear_insertion_position(),
        }
        result
    }

    /// Only publish a new private function once its body verifies. A loop body can
    /// carry the enclosing routine's signals without inheriting any LLVM values.
    fn emit_nested_function(
        &self,
        name: &str,
        typ: FunctionType<'ctx>,
        signals: Vec<sem_tree::ExceptionSpec>,
        slots: u32,
        body: impl FnOnce(FunctionValue<'ctx>) -> Result<(), CodeGenError>,
    ) -> Result<FunctionValue<'ctx>, CodeGenError> {
        let function = self.module.add_function(name, typ, Some(Linkage::Private));
        let state = FunctionState::new(signals);
        if let Err(error) = self.emit_function(function, state, slots, || body(function)) {
            let pointer = function.as_global_value().as_pointer_value();
            assert!(
                pointer.get_first_use().is_none(),
                "unverified function is in use"
            );
            // SAFETY: the builder is restored, the function has no uses, and
            // the helper cache only receives verified functions.
            unsafe { function.delete() };
            return Err(error);
        }
        Ok(function)
    }

    fn emit_helper(
        &self,
        op: &ResolvedOp,
        name: &str,
        typ: FunctionType<'ctx>,
        body: impl FnOnce(FunctionValue<'ctx>) -> Result<(), CodeGenError>,
    ) -> Result<(), CodeGenError> {
        // Every operation a helper calls has at most one result.
        let function = self.emit_nested_function(name, typ, vec![], 1, body)?;
        self.helpers
            .borrow_mut()
            .insert(record_ops::helper_key(op), (op.clone(), function));
        Ok(())
    }

    /// Find a libcluck function's declaration in the module, declaring it on first use.
    fn runtime_function(
        &self,
        symbol: &str,
        fn_type: FunctionType<'ctx>,
    ) -> Result<FunctionValue<'ctx>, CodeGenError> {
        match self.module.get_function(symbol) {
            Some(function) if function.get_type() == fn_type => Ok(function),
            Some(_) => Err(CodeGenError::BuildFailed(format!(
                "{symbol} is already declared with a different type"
            ))),
            None => Ok(self
                .module
                .add_function(symbol, fn_type, Some(Linkage::External))),
        }
    }

    /// `void CLU_RT_bad_status(uint32_t)`, which reports a status the callee can't return.
    fn bad_status_function(&self) -> Result<FunctionValue<'ctx>, CodeGenError> {
        let i32_type = self.context.i32_type();
        self.runtime_function(
            "CLU_RT_bad_status",
            self.context.void_type().fn_type(&[i32_type.into()], false),
        )
    }

    /// Bind caller-managed storage. The caller must store a value before any read.
    /// Use declaration codegen for CLU locals that can start unset.
    pub fn add_symbol(
        &self,
        name: &str,
        ptr: PointerValue<'ctx>,
        typ: &sem_tree::TypeSpec,
    ) -> Result<(), CodeGenError> {
        self.bind_symbol(
            name,
            Symbol {
                ptr,
                typ: typ.clone(),
                assignment: Assignment::CallerProvided,
            },
        )
    }

    fn bind_symbol(&self, name: &str, symbol: Symbol<'ctx>) -> Result<(), CodeGenError> {
        let mut state = self.function.borrow_mut();
        let scope = state.scopes.last_mut().unwrap();
        if scope.contains_key(name) {
            return Err(CodeGenError::SymbolAlreadyDefined(name.to_owned()));
        }
        scope.insert(name.to_owned(), symbol);
        Ok(())
    }

    /// Look up a symbol by name in the scope stack, searching from innermost to outermost.
    fn variable(&self, name: &str) -> Result<Symbol<'ctx>, CodeGenError> {
        self.function
            .borrow()
            .scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
            .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.to_owned()))
    }

    /// Return the semantic type of a symbol in scope.
    pub(super) fn symbol_type(&self, name: &str) -> Result<sem_tree::TypeSpec, CodeGenError> {
        Ok(self.variable(name)?.typ)
    }

    /// Check tracked variables before loading. Slots supplied via `add_symbol` must already
    /// contain a value, with null denoting an unset procedure or iterator.
    pub fn load_for_symbol(&self, name: &str) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
        let symbol = self.variable(name)?;
        if !matches!(symbol.assignment, Assignment::CallerProvided) {
            return symbol.load_checked(name, self);
        }
        if !matches!(
            symbol.typ,
            sem_tree::TypeSpec::Procedure(_) | sem_tree::TypeSpec::Iterator(_)
        ) {
            return symbol.load(name, self);
        }
        // Preserve the null check for caller-supplied routine slots. Check the
        // failure destination before emitting any instructions into the caller.
        outcome::caller_buffer(self)?;
        let value = symbol.load(name, self)?;
        let valid = self
            .builder
            .build_is_not_null(value.into_pointer_value(), "valid")?;
        outcome::require_initialized(self, valid)?;
        Ok(value)
    }

    /// Get the storage pointer for a symbol by name.
    pub fn get_symbol(&self, name: &str) -> Option<PointerValue<'ctx>> {
        self.function
            .borrow()
            .scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).map(|sym| sym.ptr))
    }
}

/// Trait to define the codegen functionality for an AST node.
pub trait CodeGen<'ctx> {
    fn codegen(&self, context: &CodeGenContext<'ctx>) -> Result<AnyValueEnum<'ctx>, CodeGenError>;
}

#[cfg(test)]
mod any_tests;

#[cfg(test)]
mod array_constructor_tests;

#[cfg(test)]
mod control_flow_tests;

#[cfg(test)]
mod except_tests;

#[cfg(test)]
mod main_shim_tests;

#[cfg(test)]
mod multiple_assignment_tests;

#[cfg(test)]
mod multiple_returns_tests;

#[cfg(test)]
mod own_variables_tests;

#[cfg(all(test, unix))]
mod int_ops_tests;

#[cfg(all(test, unix))]
mod iterator_tests;

#[cfg(test)]
mod power_tests;

#[cfg(test)]
mod signal_tests;

#[cfg(all(test, unix))]
mod real_ops_tests;

#[cfg(all(test, unix))]
mod small_type_ops_tests;

#[cfg(test)]
mod tests {
    use crate::codegen::CodeGen;
    use crate::semantic::library::Library;
    use crate::testing::utils::{
        analyze_str, analyze_with_library, for_each_fixture, read_sibling_fixture, register_str,
        snapshot_codegen_context,
    };
    use crate::{assert_pretty_snapshot, codegen};

    use serde::Serialize;

    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub ir: String,
    }

    #[test]
    fn string_literals_and_instance_globals_stay_in_address_space_zero() {
        let (module, _) = analyze_str(
            r#"id = proc [t: type] (x: t) returns (t) return (x) end id
               greet = proc() returns (string) return ("a") end greet
               run = proc() returns (string) return (id[string](greet())) end run"#,
        );
        let llvm_ctx = inkwell::context::Context::create();
        let target = crate::back_end::setup_target();
        let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, "clu_module", &target);
        let layout = inkwell::targets::TargetData::create("e-p:64:64-G1");
        codegen_ctx
            .module
            .set_data_layout(&layout.get_data_layout());
        module.unwrap().codegen(&codegen_ctx).unwrap();
        codegen_ctx.module.verify().unwrap();
        let descriptor = codegen_ctx.module.get_global("CLU_RT_type_string").unwrap();
        assert_eq!(
            descriptor.as_pointer_value().get_type().get_address_space(),
            inkwell::AddressSpace::default()
        );
    }

    #[test]
    fn module_uses_the_target_triple_and_data_layout() {
        let llvm_ctx = inkwell::context::Context::create();
        let target = crate::back_end::setup_target();
        let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, "clu_module", &target);
        assert_eq!(codegen_ctx.module.get_triple(), target.get_triple());
        assert_eq!(
            codegen_ctx.module.get_data_layout().as_str(),
            target.get_target_data().get_data_layout().as_str()
        );
    }

    #[test]
    fn snapshot_context_uses_x86_64_alignment() {
        let (module, _) = analyze_str(
            "p = proc()
               i: int := 0
             end p",
        );
        let llvm_ctx = inkwell::context::Context::create();
        let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
        module.unwrap().codegen(&codegen_ctx).unwrap();
        let ir = codegen_ctx.get_ir();
        assert!(
            ir.contains("target triple = \"x86_64-unknown-linux-gnu\""),
            "{ir}"
        );
        // LLVM's default layout gives i64 an ABI alignment of 4, which a store would use.
        assert!(ir.contains("store i64 0, ptr %i, align 8"), "{ir}");
    }

    #[test]
    fn test_codegen() {
        for_each_fixture(file!(), "test_inputs/good", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let (module, _) = analyze_str(&src_txt);
            let llvm_ctx = inkwell::context::Context::create();
            let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
            module.unwrap().codegen(&codegen_ctx).unwrap();
            codegen_ctx.module.verify().unwrap();
            let r = TestData {
                src: src_txt.to_owned(),
                ir: codegen_ctx.get_ir(),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_proto_definitions() {
        let first_src = read_sibling_fixture(file!(), "test_inputs/multiple/my_func_1.clu");
        let mut lib = Library::new();
        register_str(&mut lib, "my_func_1.clu", &first_src).expect("first module should register");

        let src_txt = read_sibling_fixture(file!(), "test_inputs/multiple/start_up_1.clu");
        let module = analyze_with_library(&src_txt, "start_up_1.clu", &mut lib);

        let llvm_ctx = inkwell::context::Context::create();
        let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
        module.unwrap().codegen(&codegen_ctx).unwrap();
        let r = TestData {
            src: src_txt.to_owned(),
            ir: codegen_ctx.get_ir(),
        };
        assert_pretty_snapshot!(r);
    }
}
