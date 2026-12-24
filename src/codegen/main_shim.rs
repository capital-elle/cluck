//! The platform `main` function, which runs a program's `start_up` procedure.

use super::error::CodeGenError;
use super::{outcome, CodeGenContext};
use crate::semantic::sem_tree;

impl CodeGenContext<'_> {
    /// Emit a platform `main` function that calls the CLU `start_up` procedure.
    ///
    /// `start_up` must take no parameters and return either nothing or a single `int`. `main`
    /// calls libcluck's `CLU_RT_init_v1` first, so that the collector is running before anything is
    /// allocated. Then it acts as `start_up`'s caller:
    ///
    /// - A normal return passes the exit status to `CLU_RT_finish`, which reports output lost on a
    ///   failed stdout. The status is `start_up`'s `int` truncated to C `int` (`i32`), matching
    ///   standard narrowing conversion, or 0 if it has no result.
    /// - `failure` passes the message to `CLU_RT_uncaught_failure`.
    /// - Each of `start_up`'s own exceptions passes `"unhandled exception: <name>"` to
    ///   `CLU_RT_uncaught_failure`, as a routine's implicit handler would (§12.2).
    ///
    /// `main` returns what those return, rather than calling `exit`, so tests can run it in a JIT.
    pub fn emit_main_shim(&self, start_up: &sem_tree::Procedure) -> Result<(), CodeGenError> {
        if !start_up.parameters.is_empty() {
            return Err(CodeGenError::ParameterizedStartUp);
        }
        // Check the signature that start_up was emitted with before main sizes its buffer.
        let not_found = || CodeGenError::SymbolNotFoundInScope(start_up.name.clone());
        let start_up_function = self
            .routines
            .borrow()
            .get(&start_up.name)
            .filter(|routine| routine.target == sem_tree::LinkTarget::Compiled)
            .map(|routine| routine.function)
            .ok_or_else(not_found)?;
        let signature = self
            .recorded_signature(&start_up.name)
            .ok_or_else(not_found)?;
        // The first parameter is the outcome buffer.
        let arg_count = start_up_function.count_params().saturating_sub(1) as usize;
        if arg_count > 0 {
            return Err(CodeGenError::StartUpTakesArguments(arg_count));
        }
        let returns_int = match signature.results.as_slice() {
            [] => false,
            [sem_tree::TypeSpec::Int] => true,
            [other] => return Err(CodeGenError::NonIntStartUpReturn(other.clone())),
            results => return Err(CodeGenError::MultiResultStartUp(results.len())),
        };
        if self.module.get_function("main").is_some() {
            return Err(CodeGenError::SymbolAlreadyDefined("main".to_owned()));
        }

        let i32_type = self.context.i32_type();
        let ptr_type = self.context.ptr_type(inkwell::AddressSpace::default());
        let runtime_init = self.runtime_function(
            "CLU_RT_init_v1",
            self.context.void_type().fn_type(&[], false),
        )?;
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
        let unhandled_blocks = signature
            .signals
            .iter()
            .map(|exception| {
                let label = format!("unhandled.{}", exception.name);
                self.context.append_basic_block(main_function, &label)
            })
            .collect::<Vec<_>>();

        self.builder.position_at_end(entry_block);
        let slots = outcome::slots_for(signature.max_signal_values())?;
        let buffer = self
            .builder
            .build_alloca(self.context.i64_type().array_type(slots), "out")?;
        self.builder.build_call(runtime_init, &[], "")?;
        let status = self
            .builder
            .build_call(start_up_function, &[buffer.into()], "status")?
            .try_as_basic_value()
            .basic()
            .ok_or_else(|| CodeGenError::LLVMError("start_up did not return a status.".to_owned()))?
            .into_int_value();
        let mut cases = vec![
            (i32_type.const_int(outcome::NORMAL, false), normal_block),
            (i32_type.const_int(outcome::FAILURE, false), failure_block),
        ];
        cases.extend(
            (outcome::FIRST_SIGNAL..)
                .zip(&unhandled_blocks)
                .map(|(status, &block)| (i32_type.const_int(status, false), block)),
        );
        self.builder
            .build_switch(status, bad_status_block, &cases)?;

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

        for (exception, &block) in signature.signals.iter().zip(&unhandled_blocks) {
            self.builder.position_at_end(block);
            let message = outcome::unhandled_message(&exception.name, self);
            let failed = self
                .builder
                .build_call(uncaught_failure, &[message.into()], "failed")?;
            self.builder
                .build_return(Some(&failed.try_as_basic_value().basic().unwrap()))?;
        }

        self.builder.position_at_end(bad_status_block);
        self.builder.build_call(bad_status, &[status.into()], "")?;
        self.builder.build_unreachable()?;

        if !main_function.verify(true) {
            return Err(CodeGenError::VerificationFailed);
        }
        Ok(())
    }
}
