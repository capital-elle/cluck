//! Run semantic analysis and LLVM code generation, then emit object and optional assembly files.

use inkwell::OptimizationLevel;
use inkwell::passes::PassBuilderOptions;
use inkwell::support::LLVMString;
use inkwell::targets::{CodeModel, InitializationConfig, RelocMode, Target, TargetMachine};
use std::path::{Path, PathBuf};

use crate::codegen::{self, CodeGen, CodeGenContext, CodeGenError};
use crate::error::CluckError;
use crate::{OptLevel, parser, semantic};

impl OptLevel {
    fn llvm_settings(self) -> (OptimizationLevel, &'static str) {
        match self {
            Self::O0 => (OptimizationLevel::None, "default<O0>"),
            Self::O1 => (OptimizationLevel::Less, "default<O1>"),
            Self::O2 => (OptimizationLevel::Default, "default<O2>"),
            Self::O3 => (OptimizationLevel::Aggressive, "default<O3>"),
        }
    }
}

/// Files successfully emitted for one implementation module.
#[derive(Debug)]
pub struct EmittedFiles {
    pub object: PathBuf,
    pub assembly: Option<PathBuf>,
}

/// Process a parsed module through semantic analysis and code generation, optionally emitting
/// object and assembly files.
///
/// Create `machine_target` with [`setup_target_with_opt_level`] using `cli.opt_level` so machine
/// code generation and the LLVM pass pipeline use the same level.
pub fn process_module(
    source_path: &Path,
    module: &parser::ast::Module,
    lib: &semantic::library::Library,
    cli: &crate::Cli,
    machine_target: &TargetMachine,
) -> Result<Option<EmittedFiles>, CluckError> {
    let mod_name = source_path.to_string_lossy();
    let sem_tree = semantic::analyzer::Analyzer::new(&mod_name, lib).analyze(module)?;
    if cli.dump_semantic_tree {
        println!("Module: {:#?}", sem_tree);
    }
    if cli.semantic {
        return Ok(None);
    }
    let llvm_ctx = inkwell::context::Context::create();
    let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, &mod_name, machine_target);
    sem_tree.codegen(&codegen_ctx)?;
    emit_main_shim_if_startup(&sem_tree, &codegen_ctx)?;
    if cli.dump_llir {
        println!("LLVM IR is:\n{}", codegen_ctx.get_ir());
    }
    codegen_ctx
        .module
        .verify()
        .map_err(|e| CodeGenError::LLVMError(e.to_string()))?;
    if cli.codegen {
        return Ok(None);
    }

    if !cli.no_write {
        println!("Writing output...");
        return write_output(
            source_path,
            machine_target,
            &codegen_ctx,
            cli.emit_assembly,
            cli.opt_level,
        )
        .map(Some)
        .map_err(|e| CodeGenError::LLVMError(e.to_string()).into());
    }
    Ok(None)
}

/// Emit the platform `main` shim when this module defines CLU's `start_up` entry point.
fn emit_main_shim_if_startup(
    module: &semantic::sem_tree::Module,
    context: &CodeGenContext<'_>,
) -> Result<(), CodeGenError> {
    for item in &module.components {
        if let semantic::sem_tree::TopLevelItem::Procedure(proc) = item
            && proc.name == "start_up"
        {
            return context.emit_main_shim(proc);
        }
    }
    Ok(())
}

/// Create a host target machine at the default optimization level.
pub fn setup_target() -> TargetMachine {
    setup_target_with_opt_level(OptLevel::default())
}

/// Initialize LLVM and create a host target machine at the requested optimization level.
pub fn setup_target_with_opt_level(opt_level: OptLevel) -> TargetMachine {
    let (level, _) = opt_level.llvm_settings();
    Target::initialize_native(&InitializationConfig::default())
        .expect("Failed to initialize native target");

    // Retrieve the default target triple for the current architecture
    let target_triple = TargetMachine::get_default_triple();

    // Create a target from the triple
    let target = Target::from_triple(&target_triple).expect("Failed to create target from triple");

    // Create and return the target machine
    target
        .create_target_machine(
            &target_triple,
            "generic", // CPU (you can also set specific CPU names if desired)
            "",
            level,
            RelocMode::PIC,
            CodeModel::Default,
        )
        .expect("Failed to create target machine")
}

/// Optimize the compiled module and write it to an object file, and optionally to an assembly file.
fn write_output(
    src_file: &Path,
    target_machine: &TargetMachine,
    ctx: &CodeGenContext,
    emit_assembly: bool,
    opt_level: OptLevel,
) -> Result<EmittedFiles, LLVMString> {
    let (_, pipeline) = opt_level.llvm_settings();
    ctx.module
        .run_passes(pipeline, target_machine, PassBuilderOptions::create())?;
    let output_path = object_path(src_file);
    let output_type = inkwell::targets::FileType::Object;
    let assembly = emit_assembly.then(|| assembly_path(src_file));
    if let Some(assembly_path) = &assembly {
        println!("Writing assembly to: {}", assembly_path.display());
        target_machine.write_to_file(
            &ctx.module,
            inkwell::targets::FileType::Assembly,
            assembly_path,
        )?;
    }
    println!("Writing output to: {}", output_path.display());
    target_machine.write_to_file(&ctx.module, output_type, &output_path)?;
    Ok(EmittedFiles {
        object: output_path,
        assembly,
    })
}

/// Append an extension to a path, preserving the original extension if present.
fn appended_extension(path: &Path, extension: &str) -> PathBuf {
    let mut result = path.as_os_str().to_owned();
    result.push(".");
    result.push(extension);
    result.into()
}

/// Path of the object emitted for an implementation source file.
pub fn object_path(source: &Path) -> PathBuf {
    appended_extension(source, "o")
}

/// Path of the assembly emitted for an implementation source file.
pub fn assembly_path(source: &Path) -> PathBuf {
    appended_extension(source, "s")
}

#[test]
fn optimization_flags_select_matching_machine_and_pass_levels() {
    use clap::Parser;

    for (flag, machine, pipeline) in [
        ("-O0", OptimizationLevel::None, "default<O0>"),
        ("-O1", OptimizationLevel::Less, "default<O1>"),
        ("-O2", OptimizationLevel::Default, "default<O2>"),
        ("-O3", OptimizationLevel::Aggressive, "default<O3>"),
    ] {
        let cli = crate::Cli::try_parse_from(["cluck", flag]).unwrap();
        assert_eq!(cli.opt_level.llvm_settings(), (machine, pipeline), "{flag}");
    }
}
