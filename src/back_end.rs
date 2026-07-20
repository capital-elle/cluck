use inkwell::support::LLVMString;
use inkwell::targets::{CodeModel, InitializationConfig, RelocMode, Target, TargetMachine};
use inkwell::OptimizationLevel;

use crate::codegen::{self, CodeGen, CodeGenContext, CodeGenError};
use crate::error::CluckError;
use crate::{parser, semantic};

pub fn process_module(
    mod_name: &str,
    module: &parser::ast::Module,
    lib: &semantic::library::Library,
    cli: &crate::Cli,
    machine_target: &TargetMachine,
) -> Result<(), CluckError> {
    let sem_tree = semantic::analyzer::Analyzer::new(mod_name, lib).analyze(module)?;
    if cli.dump_semantic_tree {
        println!("Module: {:#?}", sem_tree);
    }
    if cli.semantic {
        return Ok(());
    }
    let llvm_ctx = inkwell::context::Context::create();
    let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, mod_name);
    sem_tree.codegen(&codegen_ctx)?;
    if let Some(has_return) = start_up_has_return(module) {
        codegen_ctx.make_top_level(has_return)?;
    }
    if cli.dump_llir {
        println!("LLVM IR is:\n{}", codegen_ctx.get_ir());
    }
    if cli.codegen {
        return Ok(());
    }

    if !cli.no_write {
        println!("Writing output...");
        write_output(mod_name, machine_target, &codegen_ctx)
            .map_err(|e| CodeGenError::LLVMError(e.to_string()))?;
    }
    Ok(())
}

/// If `module` defines `start_up`, returns whether it has a return value.
fn start_up_has_return(module: &parser::ast::Module) -> Option<bool> {
    for item in &module.components {
        let parser::ast::TopLevelItem::Procedure(proc) = item;
        if proc.name == "start_up" {
            return Some(!proc.returns.is_empty());
        }
    }
    None
}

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

fn write_output(
    src_file: &str,
    target_machine: &TargetMachine,
    ctx: &CodeGenContext,
) -> Result<(), LLVMString> {
    let output_file = format!("{}.o", src_file);
    let assembly_file = format!("{}.a", src_file);
    let output_path = std::path::Path::new(&output_file);
    let assembly_path = std::path::Path::new(&assembly_file);
    let output_type = inkwell::targets::FileType::Object;
    println!("Writing assembly to: {:?}", assembly_file);
    target_machine.write_to_file(
        &ctx.module,
        inkwell::targets::FileType::Assembly,
        assembly_path,
    )?;
    println!("Writing output to: {:?}", output_file);
    target_machine.write_to_file(&ctx.module, output_type, output_path)
}
