//! Structures and traits for generating LLVM IR from the semantic tree.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::data_layout::DataLayout;
use inkwell::module::{Linkage, Module};
use inkwell::targets::{TargetMachine, TargetTriple};
use inkwell::types::BasicTypeEnum;
use inkwell::values::{
    AnyValueEnum, BasicMetadataValueEnum, BasicValueEnum, FunctionValue, PointerValue,
};

use crate::semantic::builtins::ResolvedOp;
use crate::semantic::sem_tree;

use self::typespec::LLVMTypes;

mod bool_ops;
mod builtin;
mod char_ops;
mod error;
pub use error::CodeGenError;
mod expression;
mod int_ops;
mod main_shim;
mod module;
mod null_ops;
mod outcome;
mod real_ops;
mod record;
mod record_ops;
mod routine;
mod statement;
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
    let func_name = match target {
        sem_tree::Primary::Identifier(name) => name,
        _ => return Err(CodeGenError::UnsupportedType),
    };
    let func = lookup_function(func_name, context)?;
    let signature = context.proc_signature(target)?;
    let results = signature.returns;
    if let Some(expected) = expected_results {
        if results.len() != expected {
            return Err(CodeGenError::BuildFailed(format!(
                "{func_name} returns {} results, expected {expected}",
                results.len()
            )));
        }
    }
    let arg_vals = args
        .iter()
        .map(|arg| to_call_arg(arg.codegen(context)?))
        .collect::<Result<Vec<_>, _>>()?;

    let buffer = outcome::call_routine(func, &arg_vals, &signature.signals, context)?;
    if expected_results.is_none() {
        return Ok(Vec::new());
    }
    // The routine's buffer was sized from these results, so every slot index fits a u32.
    results
        .iter()
        .zip(0u32..)
        .map(|(typ, slot)| outcome::load_slot(buffer, slot, typ, "result", context))
        .collect()
}

/// The symbol of a CLU procedure. The lexer lowercases every identifier, so the uppercase prefix
/// keeps a proc such as `pow` from replacing the C library function of that name.
pub(crate) fn proc_symbol(name: &str) -> String {
    format!("CLU_proc_{name}")
}

/// The symbol of a compiled CLU iterator. Its prefix differs from a procedure's, so a caller that
/// mistakes one for the other fails to link instead of calling a function of the wrong type.
pub(crate) fn iter_symbol(name: &str) -> String {
    format!("CLU_iter_{name}")
}

/// Find a CLU procedure that has been declared in the module.
fn lookup_function<'ctx>(
    name: &str,
    context: &CodeGenContext<'ctx>,
) -> Result<FunctionValue<'ctx>, CodeGenError> {
    context
        .module
        .get_function(&proc_symbol(name))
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
}

/// What a call site needs to know about a CLU procedure beyond its LLVM type, which is the same
/// for every routine with the same arguments.
#[derive(Debug, Clone, PartialEq)]
struct ProcSignature {
    returns: Vec<sem_tree::TypeSpec>,
    /// Sorted by name.
    signals: Vec<sem_tree::ExceptionSpec>,
}

impl ProcSignature {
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
pub struct CodeGenContext<'ctx> {
    pub context: &'ctx Context,
    pub builder: Builder<'ctx>,
    pub module: Module<'ctx>,
    scopes: RefCell<Vec<HashMap<String, Symbol<'ctx>>>>,
    /// The loops enclosing the code being emitted, innermost last.
    loops: RefCell<Vec<LoopTargets<'ctx>>>,
    /// The `except` statements enclosing the code being emitted, innermost last.
    handlers: RefCell<Vec<HandlerFrame<'ctx>>>,
    /// The signature of every CLU procedure declared in the module, by CLU name.
    procs: RefCell<HashMap<String, ProcSignature>>,
    /// The outcome buffer that calls in the routine being emitted share, if it makes any.
    outcome_buffer: Cell<Option<PointerValue<'ctx>>>,
    /// The exceptions of the routine being emitted, sorted by name, which number its statuses.
    routine_signals: RefCell<Vec<sem_tree::ExceptionSpec>>,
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
            scopes: RefCell::new(vec![HashMap::new()]),
            loops: RefCell::new(vec![]),
            handlers: RefCell::new(vec![]),
            procs: RefCell::new(HashMap::new()),
            outcome_buffer: Cell::new(None),
            routine_signals: RefCell::new(Vec::new()),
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
        self.scopes.borrow_mut().push(HashMap::new());
        let result = body();
        self.scopes.borrow_mut().pop();
        result
    }

    /// Emit `body` as the innermost loop, where `break` and `continue` branch to `targets`. The
    /// loop is left whether or not `body` succeeds.
    pub fn with_loop<T>(
        &self,
        targets: LoopTargets<'ctx>,
        body: impl FnOnce() -> Result<T, CodeGenError>,
    ) -> Result<T, CodeGenError> {
        self.loops.borrow_mut().push(targets);
        let result = body();
        self.loops.borrow_mut().pop();
        result
    }

    /// Return the branch targets of the innermost enclosing loop, if any.
    pub fn innermost_loop(&self) -> Option<LoopTargets<'ctx>> {
        self.loops.borrow().last().copied()
    }

    /// Emit `body` inside an `except` statement's handler frame, popping it whether or not
    /// `body` succeeds.
    pub(super) fn with_handlers<T>(
        &self,
        frame: HandlerFrame<'ctx>,
        body: impl FnOnce() -> Result<T, CodeGenError>,
    ) -> Result<T, CodeGenError> {
        self.handlers.borrow_mut().push(frame);
        let result = body();
        self.handlers.borrow_mut().pop();
        result
    }

    /// Find the innermost enclosing handler for `name`, if any. Within a frame, a `when` naming
    /// `name` wins over `others`.
    pub(super) fn resolve_handler(&self, name: &str) -> Option<HandlerTarget<'ctx>> {
        self.handlers.borrow().iter().rev().find_map(|frame| {
            frame
                .handlers
                .iter()
                .find(|handler| handler.names.iter().any(|n| n == name))
                .map(|handler| handler.target.clone())
                .or_else(|| frame.others.clone())
        })
    }

    /// Record the signature of a CLU procedure that the module declares.
    fn register_proc(&self, name: &str, signature: ProcSignature) {
        self.procs.borrow_mut().insert(name.to_owned(), signature);
    }

    /// The signature recorded when the module declared the procedure `name`.
    fn recorded_signature(&self, name: &str) -> Option<ProcSignature> {
        self.procs.borrow().get(name).cloned()
    }

    /// The signature of the procedure that a call targets.
    fn proc_signature(&self, target: &sem_tree::Primary) -> Result<ProcSignature, CodeGenError> {
        let sem_tree::Primary::Identifier(name) = target else {
            return Err(CodeGenError::UnsupportedType);
        };
        self.recorded_signature(name)
            .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.clone()))
    }

    /// The outcome buffer of the routine being emitted.
    fn outcome_buffer(&self) -> Result<PointerValue<'ctx>, CodeGenError> {
        self.outcome_buffer.get().ok_or_else(|| {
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

    /// Emit the body of helper `function` for `op` with `body`, in the middle of emitting another
    /// routine. The helper's calls share a one-slot outcome buffer, since every operation a
    /// helper calls has at most one result.
    ///
    /// The builder and outcome buffer are restored whether or not `body` succeeds, and a helper
    /// that fails is deleted, so the module stays valid and a later use can't call it.
    fn emit_helper(
        &self,
        op: &ResolvedOp,
        function: FunctionValue<'ctx>,
        body: impl FnOnce() -> Result<(), CodeGenError>,
    ) -> Result<(), CodeGenError> {
        let saved_block = self.builder.get_insert_block();
        let saved_buffer = self.outcome_buffer.get();
        let saved_handlers = self.handlers.take();
        let result = (|| {
            let entry = self.context.append_basic_block(function, "entry");
            self.builder.position_at_end(entry);
            let buffer_type = self.context.i64_type().array_type(1);
            self.outcome_buffer
                .set(Some(self.builder.build_alloca(buffer_type, "buffer")?));
            body()?;
            if function.verify(true) {
                Ok(())
            } else {
                Err(CodeGenError::VerificationFailed)
            }
        })();
        self.handlers.replace(saved_handlers);
        self.outcome_buffer.set(saved_buffer);
        match saved_block {
            Some(block) => self.builder.position_at_end(block),
            None => self.builder.clear_insertion_position(),
        }
        match result {
            Ok(()) => {
                self.helpers
                    .borrow_mut()
                    .insert(record_ops::helper_key(op), (op.clone(), function));
                Ok(())
            }
            Err(error) => {
                // SAFETY: nothing refers to the helper yet, since its callers are emitted after
                // it and it was never added to `helpers`.
                unsafe { function.delete() };
                Err(error)
            }
        }
    }

    /// Find a libcluck function's declaration in the module, declaring it on first use.
    fn runtime_function(
        &self,
        symbol: &str,
        fn_type: inkwell::types::FunctionType<'ctx>,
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

    /// Add a new symbol to the current scope.
    pub fn add_symbol(
        &self,
        name: &str,
        ptr: PointerValue<'ctx>,
        typ: &sem_tree::TypeSpec,
    ) -> Result<(), CodeGenError> {
        let mut scopes = self.scopes.borrow_mut();
        let scope = scopes.last_mut().unwrap();
        if scope.contains_key(name) {
            return Err(CodeGenError::SymbolAlreadyDefined(name.to_owned()));
        }
        scope.insert(
            name.to_owned(),
            Symbol {
                ptr,
                typ: typ.clone(),
            },
        );
        Ok(())
    }

    /// Look up a symbol by name in the scope stack, searching from innermost to outermost.
    fn lookup(&self, name: &str) -> Option<Symbol<'ctx>> {
        self.scopes
            .borrow()
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
    }

    /// Return the semantic type of a symbol in scope.
    pub(super) fn symbol_type(&self, name: &str) -> Result<sem_tree::TypeSpec, CodeGenError> {
        self.lookup(name)
            .map(|symbol| symbol.typ)
            .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.to_owned()))
    }

    /// Load the value of a symbol by name, using the symbol's type to determine the LLVM type.
    pub fn load_for_symbol(&self, name: &str) -> Result<BasicValueEnum<'ctx>, CodeGenError> {
        let symbol = self
            .lookup(name)
            .ok_or(CodeGenError::SymbolNotFoundInScope(name.to_string()))?;

        Ok(self
            .builder
            .build_load(symbol.typ.to_basic_type(self), symbol.ptr, name)?)
    }

    /// Get the storage pointer for a symbol by name.
    pub fn get_symbol(&self, name: &str) -> Option<PointerValue<'ctx>> {
        self.scopes
            .borrow()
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

    // A string is a pointer in address space 0, so its literal must be too, even when the target
    // puts globals somewhere else by default.
    #[test]
    fn string_literals_stay_in_address_space_zero() {
        let (module, _) = analyze_str(
            r#"greet = proc() returns (string)
                 return ("a")
               end greet"#,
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
