use crate::lex::token;
use clap::Parser;
use codegen::{CodeGen, CodeGenContext};
use inkwell::support::LLVMString;
use inkwell::targets::{CodeModel, InitializationConfig, RelocMode, Target, TargetMachine};
use inkwell::OptimizationLevel;
use lex::LexicalError;
use lex::Token;

use std::process::exit;

mod codegen;
mod lex;
mod parser;
mod semantic;
mod testing;

#[derive(Parser, Debug)]
#[command(name = "cluck", version = "0.1.0")]
struct Cli {
    /// Stop the compiler after the lexing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub lex: bool,
    /// Stop the compiler after the parsing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub parse: bool,
    #[arg(short, long, hide = true)]
    pub semantic: bool,
    /// Stop the compiler after the codegen phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub codegen: bool,
    /// Whether we should dump the tokens to the console.
    #[arg(long("dl"), hide = true)]
    pub dump_lex: bool,
    /// Whether we should dump the parse tree to the console.
    #[arg(long("dp"), hide = true)]
    pub dump_parse: bool,
    #[arg(long("dst"), hide = true)]
    pub dump_semantic_tree: bool,
    #[arg(long("dlib"), hide = true)]
    pub dump_lib: bool,

    #[arg(long("no-write"))]
    pub no_write: bool,

    #[arg(long("dir"), hide = true)]
    pub dump_llir: bool,

    pub files: Vec<String>,
}

fn validate_tokens(
    tokens: &Vec<Result<token::Token, lex::LexicalError>>,
) -> Result<Vec<token::Token>, Vec<LexicalError>> {
    let mut valid_tokens = vec![];
    let mut errors = vec![];
    for t in tokens {
        match t {
            Ok(tok) => valid_tokens.push(tok.clone()),
            Err(e) => errors.push(e.clone()),
        }
    }
    if !errors.is_empty() {
        Err(errors)
    } else {
        Ok(valid_tokens)
    }
}
fn lex_file(file: &str) -> Vec<Token> {
    let src = std::fs::read_to_string(file).unwrap();
    let lexer = token::lex_src(&src);
    let tokens: Vec<_> = lexer.collect();
    let lex_res = validate_tokens(&tokens);
    if lex_res.is_err() {
        println!("Errors found in processing phase.  Exiting...");
        for e in lex_res.unwrap_err() {
            println!("{:?}", e);
        }
        exit(1);
    }
    lex_res.unwrap()
}

fn main() {
    let cli = Cli::parse();
    if cli.files.is_empty() {
        println!("No files given.  Exiting...");
        exit(0);
    }
    let mut modules = vec![];

    for file in &cli.files {
        if cli.files.len() > 1 {
            println!("Processing file: {}", file);
        }
        let all_tokens = lex_file(file);

        if cli.dump_lex {
            println!("Tokens: {:?}", all_tokens);
        }

        if cli.lex {
            continue;
        }

        // move on to the parse phase
        let mut token_stream = lex::TokenStream::new(all_tokens);
        let ast = match parser::parse_module(&mut token_stream) {
            Ok(ast) => ast,
            Err(e) => {
                println!("Error parsing file: {}", file);
                println!("{:?}", e);
                exit(1);
            }
        };

        if cli.dump_parse {
            println!("AST: {:#?}", ast);
        }

        // we're going to store the modules for another pass because eventually we're going
        // to need to merge specs before going on to the codegen phase.
        modules.push((file, ast));
    }

    let mut lib = semantic::library::Library::new();
    for (f, m) in &modules {
        lib.process_module(f, m)
            .expect("Failed to process the library");
    }

    if cli.dump_lib {
        println!("Library: {:#?}", lib);
    }

    if cli.lex || cli.parse {
        return;
    }

    let machine_target = setup_target();
    for m in &modules {
        let sem_tree = semantic::analyzer::Analyzer::new(&m.0, &lib)
            .analyze(&m.1)
            .expect("Failed to analyze");
        if cli.dump_semantic_tree {
            println!("Module: {:#?}", sem_tree);
        }
        if cli.semantic {
            continue;
        }
        let llvm_ctx = inkwell::context::Context::create();
        let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx, m.0);
        sem_tree.codegen(&codegen_ctx).expect("msg");

        if is_start_up(&m.1) {
            codegen_ctx.make_top_level(true);
        }

        if cli.dump_llir {
            println!("LLVM IR is:\n{}", codegen_ctx.get_ir());
        }
        if cli.codegen {
            continue;
        }

        if !cli.no_write {
            println!("Writing output...");
            write_output(m.0, &machine_target, &codegen_ctx).expect("Failed to write output");
        }
    }
}

fn is_start_up(module: &parser::ast::Module) -> bool {
    for item in &module.component {
        if let parser::ast::TopLevelItem::Procedure(proc) = item {
            if proc.name == "start_up" {
                return true;
            }
        }
    }
    false
}

fn setup_target() -> TargetMachine {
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
            RelocMode::Default,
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
    target_machine
        .write_to_file(
            &ctx.module,
            inkwell::targets::FileType::Assembly,
            assembly_path,
        )
        .expect("Failed to write assembly file");
    println!("Writing output to: {:?}", output_file);
    target_machine.write_to_file(&ctx.module, output_type, output_path)
}
