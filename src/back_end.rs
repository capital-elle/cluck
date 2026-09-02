//! Run semantic analysis and LLVM code generation, then emit object and optional assembly files.

use inkwell::support::LLVMString;
use inkwell::targets::{CodeModel, InitializationConfig, RelocMode, Target, TargetMachine};
use inkwell::OptimizationLevel;
use std::path::{Path, PathBuf};

use crate::codegen::{self, CodeGen, CodeGenContext, CodeGenError};
use crate::error::CluckError;
use crate::{parser, semantic};

/// Process a parsed module through semantic analysis and code generation, optionally emitting
/// object and assembly files.
pub fn process_module(
    source_path: &Path,
    module: &parser::ast::Module,
    lib: &semantic::library::Library,
    cli: &crate::Cli,
    machine_target: &TargetMachine,
) -> Result<(), CluckError> {
    let mod_name = source_path.to_string_lossy();
    let sem_tree = semantic::analyzer::Analyzer::new(&mod_name, lib).analyze(module)?;
    if cli.dump_semantic_tree {
        println!("Module: {:#?}", sem_tree);
    }
    if cli.semantic {
        return Ok(());
    }
    let llvm_ctx = inkwell::context::Context::create();
    let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, &mod_name);
    sem_tree.codegen(&codegen_ctx)?;
    emit_main_shim_if_startup(module, &codegen_ctx)?;
    if cli.dump_llir {
        println!("LLVM IR is:\n{}", codegen_ctx.get_ir());
    }
    if cli.codegen {
        return Ok(());
    }

    if !cli.no_write {
        println!("Writing output...");
        write_output(source_path, machine_target, &codegen_ctx, cli.emit_assembly)
            .map_err(|e| CodeGenError::LLVMError(e.to_string()))?;
    }
    Ok(())
}

/// Emit the platform `main` shim when this module defines CLU's `start_up` entry point.
fn emit_main_shim_if_startup(
    module: &parser::ast::Module,
    context: &CodeGenContext<'_>,
) -> Result<(), CodeGenError> {
    for item in &module.components {
        let parser::ast::TopLevelItem::Procedure(proc) = &item.node;
        if proc.name == "start_up" {
            return context.emit_main_shim(!proc.returns.is_empty());
        }
    }
    Ok(())
}

/// Initialize LLVM and create a target machine for the host architecture.
pub fn setup_target() -> TargetMachine {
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
            OptimizationLevel::None,
            RelocMode::PIC,
            CodeModel::Default,
        )
        .expect("Failed to create target machine")
}

/// Write the compiled module to an object file, and optionally to an assembly file.
fn write_output(
    src_file: &Path,
    target_machine: &TargetMachine,
    ctx: &CodeGenContext,
    emit_assembly: bool,
) -> Result<(), LLVMString> {
    let output_path = appended_extension(src_file, "o");
    let output_type = inkwell::targets::FileType::Object;
    if emit_assembly {
        let assembly_path = appended_extension(src_file, "s");
        println!("Writing assembly to: {}", assembly_path.display());
        target_machine.write_to_file(
            &ctx.module,
            inkwell::targets::FileType::Assembly,
            &assembly_path,
        )?;
    }
    println!("Writing output to: {}", output_path.display());
    target_machine.write_to_file(&ctx.module, output_type, &output_path)
}

/// Append an extension to a path, preserving the original extension if present.
fn appended_extension(path: &Path, extension: &str) -> PathBuf {
    let mut result = path.as_os_str().to_owned();
    result.push(".");
    result.push(extension);
    result.into()
}
