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

use crate::semantic::sem_tree;

use self::typespec::LLVMTypes;

mod builtin;
mod error;
pub use error::CodeGenError;
mod expression;
mod int_ops;
mod module;
mod outcome;
mod real_ops;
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
    let results = context.proc_results(target)?;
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

    let buffer = outcome::call_routine(func, &arg_vals, context)?;
    let Some(expected) = expected_results else {
        return Ok(Vec::new());
    };
    (0..expected)
        .zip(&results)
        .map(|(index, typ)| {
            let slot = u32::try_from(index)
                .map_err(|_| CodeGenError::BuildFailed("too many results".to_owned()))?;
            outcome::load_slot(buffer, slot, typ, "result", context)
        })
        .collect()
}

/// The symbol of a CLU procedure. The lexer lowercases every identifier, so the uppercase prefix
/// keeps a proc such as `pow` from replacing the C library function of that name.
pub(crate) fn proc_symbol(name: &str) -> String {
    format!("CLU_proc_{name}")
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

/// The blocks that `break` and `continue` branch to inside one enclosing loop.
#[derive(Debug, Clone, Copy)]
pub struct LoopTargets<'ctx> {
    /// Where `continue` goes: the block that re-evaluates the loop condition.
    pub continue_block: BasicBlock<'ctx>,
    /// Where `break` goes: the first block after the loop.
    pub break_block: BasicBlock<'ctx>,
}

#[derive(Debug)]
pub struct CodeGenContext<'ctx> {
    pub context: &'ctx Context,
    pub builder: Builder<'ctx>,
    pub module: Module<'ctx>,
    scopes: RefCell<Vec<HashMap<String, Symbol<'ctx>>>>,
    /// The loops enclosing the code being emitted, innermost last.
    loops: RefCell<Vec<LoopTargets<'ctx>>>,
    /// The result types of every CLU procedure declared in the module, by CLU name.
    procs: RefCell<HashMap<String, Vec<sem_tree::TypeSpec>>>,
    /// The outcome buffer that calls in the routine being emitted share, if it makes any.
    outcome_buffer: Cell<Option<PointerValue<'ctx>>>,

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
            procs: RefCell::new(HashMap::new()),
            outcome_buffer: Cell::new(None),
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

    /// Record the result types of a CLU procedure that the module declares.
    fn register_proc(&self, name: &str, returns: &[sem_tree::TypeSpec]) {
        self.procs
            .borrow_mut()
            .insert(name.to_owned(), returns.to_vec());
    }

    /// The result types recorded when the module declared the procedure `name`.
    fn recorded_results(&self, name: &str) -> Option<Vec<sem_tree::TypeSpec>> {
        self.procs.borrow().get(name).cloned()
    }

    /// The result types of the procedure that a call targets.
    fn proc_results(
        &self,
        target: &sem_tree::Primary,
    ) -> Result<Vec<sem_tree::TypeSpec>, CodeGenError> {
        let sem_tree::Primary::Identifier(name) = target else {
            return Err(CodeGenError::UnsupportedType);
        };
        self.recorded_results(name)
            .ok_or_else(|| CodeGenError::SymbolNotFoundInScope(name.clone()))
    }

    /// The outcome buffer of the routine being emitted.
    fn outcome_buffer(&self) -> Result<PointerValue<'ctx>, CodeGenError> {
        self.outcome_buffer.get().ok_or_else(|| {
            CodeGenError::BuildFailed("a call was emitted outside a sized routine".to_owned())
        })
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

    /// Emit a platform `main` function that calls the CLU `start_up` procedure.
    ///
    /// `start_up` must take no parameters and return either nothing or a single `int`. `main`
    /// calls libcluck's `CLU_RT_init` first, so that the collector is running before anything is
    /// allocated. Then it acts as `start_up`'s caller:
    ///
    /// - A normal return passes the exit status to `CLU_RT_finish`, which reports output lost on a
    ///   failed stdout. The status is `start_up`'s `int` truncated to C `int` (`i32`), matching
    ///   standard narrowing conversion, or 0 if it has no result.
    /// - `failure` passes the message to `CLU_RT_uncaught_failure`.
    ///
    /// `main` returns what those return, rather than calling `exit`, so tests can run it in a JIT.
    pub fn emit_main_shim(
        &self,
        start_up: &sem_tree::Procedure,
    ) -> Result<(), error::CodeGenError> {
        // Check the signature that start_up was emitted with, since main's buffer is sized from it.
        let not_found = || error::CodeGenError::SymbolNotFoundInScope(start_up.name.clone());
        let start_up_function = self
            .module
            .get_function(&proc_symbol(&start_up.name))
            .ok_or_else(not_found)?;
        let returns = self
            .recorded_results(&start_up.name)
            .ok_or_else(not_found)?;
        // The first parameter is the outcome buffer.
        let arg_count = start_up_function.count_params().saturating_sub(1) as usize;
        if arg_count > 0 {
            return Err(error::CodeGenError::StartUpTakesArguments(arg_count));
        }
        let returns_int = match returns.as_slice() {
            [] => false,
            [sem_tree::TypeSpec::Int] => true,
            [other] => return Err(error::CodeGenError::NonIntStartUpReturn(other.clone())),
            results => return Err(error::CodeGenError::MultiResultStartUp(results.len())),
        };
        if self.module.get_function("main").is_some() {
            return Err(error::CodeGenError::SymbolAlreadyDefined("main".to_owned()));
        }

        let i32_type = self.context.i32_type();
        let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());
        let runtime_init =
            self.runtime_function("CLU_RT_init", self.context.void_type().fn_type(&[], false))?;
        let finish =
            self.runtime_function("CLU_RT_finish", i32_type.fn_type(&[i32_type.into()], false))?;
        let uncaught_failure = self.runtime_function(
            "CLU_RT_uncaught_failure",
            i32_type.fn_type(&[ptr_type.into()], false),
        )?;
        let bad_status = self.bad_status_function()?;

        let main_function = self
            .module
            .add_function("main", i32_type.fn_type(&[], false), None);
        let entry_block = self.context.append_basic_block(main_function, "entry");
        let normal_block = self.context.append_basic_block(main_function, "normal");
        let failure_block = self.context.append_basic_block(main_function, "failure");
        let bad_status_block = self.context.append_basic_block(main_function, "bad_status");

        self.builder.position_at_end(entry_block);
        // One slot holds either the int result or failure's message.
        let buffer = self
            .builder
            .build_alloca(self.context.i64_type().array_type(1), "out")?;
        self.builder.build_call(runtime_init, &[], "")?;
        let status = self
            .builder
            .build_call(start_up_function, &[buffer.into()], "status")?
            .try_as_basic_value()
            .basic()
            .ok_or_else(|| {
                error::CodeGenError::LLVMError("start_up did not return a status.".to_owned())
            })?
            .into_int_value();
        self.builder.build_switch(
            status,
            bad_status_block,
            &[
                (i32_type.const_int(outcome::NORMAL, false), normal_block),
                (i32_type.const_int(outcome::FAILURE, false), failure_block),
            ],
        )?;

        self.builder.position_at_end(normal_block);
        let exit_status = if returns_int {
            let result = outcome::load_slot(buffer, 0, &sem_tree::TypeSpec::Int, "result", self)?
                .into_int_value();
            self.builder
                .build_int_truncate(result, i32_type, "exit_status")?
        } else {
            i32_type.const_zero()
        };
        let exit = self
            .builder
            .build_call(finish, &[exit_status.into()], "exit")?;
        self.builder
            .build_return(Some(&exit.try_as_basic_value().basic().unwrap()))?;

        self.builder.position_at_end(failure_block);
        let message = outcome::load_slot(buffer, 0, &sem_tree::TypeSpec::String, "message", self)?;
        let failed = self
            .builder
            .build_call(uncaught_failure, &[message.into()], "failed")?;
        self.builder
            .build_return(Some(&failed.try_as_basic_value().basic().unwrap()))?;

        self.builder.position_at_end(bad_status_block);
        self.builder.build_call(bad_status, &[status.into()], "")?;
        self.builder.build_unreachable()?;

        if !main_function.verify(true) {
            return Err(error::CodeGenError::VerificationFailed);
        }
        Ok(())
    }
}

/// Trait to define the codegen functionality for an AST node.
pub trait CodeGen<'ctx> {
    fn codegen(
        &self,
        context: &CodeGenContext<'ctx>,
    ) -> Result<AnyValueEnum<'ctx>, error::CodeGenError>;
}

#[cfg(test)]
mod array_constructor_tests;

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

#[cfg(test)]
mod power_tests;

#[cfg(all(test, unix))]
mod real_ops_tests;

#[cfg(test)]
mod tests {
    use crate::codegen::CodeGen;
    use crate::semantic::library::Library;
    use crate::testing::utils::{
        analyze_str, analyze_with_library, for_each_fixture, jit_engine, proc0, proc1,
        read_sibling_fixture, register_str, snapshot_codegen_context,
    };
    use crate::{assert_pretty_snapshot, codegen};

    use serde::Serialize;

    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub ir: String,
    }

    #[derive(Debug, Serialize)]
    struct TestError {
        pub src: String,
        pub error: String,
    }

    #[test]
    fn boolean_not_executes() {
        let fixture = read_sibling_fixture(file!(), "test_inputs/good/boolean_not.clu");
        let src = format!(
            "{fixture}\ncheck = proc() returns (int)
              if invert(true) then return (1) end
              if ~invert(false) then return (2) end
              if composed(true, false) then return (3) end
              if ~composed(true, true) then return (4) end
              if ~composed(false, false) then return (5) end
              if ~literals() then return (6) end
              if nested_cand(false, false) then return (7) end
              if nested_cand(false, true) then return (8) end
              if ~nested_cand(true, false) then return (9) end
              if nested_cand(true, true) then return (10) end
              if ~nested_cor(false, false) then return (11) end
              if nested_cor(false, true) then return (12) end
              if ~nested_cor(true, false) then return (13) end
              if ~nested_cor(true, true) then return (14) end
              return (0)
            end check"
        );
        let (module, _) = analyze_str(&src);
        let llvm_ctx = inkwell::context::Context::create();
        let target = crate::back_end::setup_target();
        let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, "clu_module", &target);
        module.unwrap().codegen(&codegen_ctx).unwrap();
        codegen_ctx.module.verify().unwrap();
        let engine = jit_engine(&codegen_ctx.module);
        // SAFETY: check takes no arguments.
        let result = unsafe { proc0(&engine, "check")() };
        assert_eq!(result, 0);
    }

    #[test]
    fn real_negation_executes() {
        let fixture = read_sibling_fixture(file!(), "test_inputs/good/real_negation.clu");
        let (module, _) = analyze_str(&fixture);
        let llvm_ctx = inkwell::context::Context::create();
        let target = crate::back_end::setup_target();
        let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, "clu_module", &target);
        module.unwrap().codegen(&codegen_ctx).unwrap();
        codegen_ctx.module.verify().unwrap();
        let engine = jit_engine(&codegen_ctx.module);
        // SAFETY: each proc in real_negation.clu takes zero or one CLU real (f64) and returns one.
        unsafe {
            let real = |name| {
                let function = proc1::<f64>(&engine, name);
                move |x| f64::from_bits(function(x))
            };
            let neg = real("neg");
            let literal = proc0(&engine, "literal");
            let inv_square = real("inv_square");
            let double_neg = real("double_neg");

            assert_eq!(neg(1.5), -1.5);
            assert_eq!(neg(-3.25), 3.25);
            assert_eq!(neg(0.0).to_bits(), (-0.0_f64).to_bits());
            assert_eq!(neg(-0.0).to_bits(), 0.0_f64.to_bits());
            assert_eq!(neg(f64::MAX), f64::MIN);
            assert_eq!(neg(f64::MIN), f64::MAX);
            assert_eq!(
                neg(f64::from_bits(1)).to_bits(),
                (-f64::from_bits(1)).to_bits()
            );
            assert_eq!(neg(f64::INFINITY), f64::NEG_INFINITY);
            assert_eq!(f64::from_bits(literal()), -2.0);
            assert_eq!(inv_square(2.0), 0.25);
            assert_eq!(inv_square(-4.0), 0.0625);
            assert_eq!(double_neg(2.5), 2.5);
        }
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
    fn test_codegen_failures() {
        for_each_fixture(file!(), "test_inputs/bad", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let (module, _) = analyze_str(&src_txt);

            // This will catch the semantic errors found during analysis
            if let Err(e) = module {
                let r = TestError {
                    src: src_txt.to_owned(),
                    error: format!("{:?}", e),
                };
                assert_pretty_snapshot!(r);
                return;
            }

            let llvm_ctx = inkwell::context::Context::create();
            let codegen_ctx = snapshot_codegen_context(&llvm_ctx, "clu_module");
            let res = module.unwrap().codegen(&codegen_ctx);
            let r = TestError {
                src: src_txt.to_owned(),
                error: format!("{:?}", res.unwrap_err()),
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
