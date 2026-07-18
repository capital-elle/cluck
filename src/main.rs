use clap::Parser;

use std::process::exit;

use cluck::{back_end, front_end, semantic, Cli};

/// A source file that's made it through lexing and parsing, paired with its path so later
/// phases (library building, codegen) can report which file they're working on.
struct ParsedFile<'a> {
    path: &'a str,
    ast: cluck::parser::ast::Module,
}

fn main() {
    let cli = Cli::parse();
    if cli.files.is_empty() {
        println!("No files given.  Exiting...");
        exit(0);
    }
    let mut modules = vec![];
    let mut had_error = false;

    for file in &cli.files {
        if cli.files.len() > 1 {
            println!("Processing file: {}", file);
        }
        match front_end::process_file(file, &cli) {
            Ok(Some(ast)) => modules.push(ParsedFile { path: file, ast }),
            Ok(None) => continue,
            Err(e) => {
                eprintln!("Error processing {}: {}", file, e);
                had_error = true;
            }
        }
    }

    let mut lib = semantic::library::Library::new();
    for m in &modules {
        if let Err(e) = lib.process_module(m.path, &m.ast) {
            eprintln!("Error building library entry for {}: {}", m.path, e);
            had_error = true;
        }
    }

    if cli.dump_lib {
        println!("Library: {:#?}", lib);
    }

    if had_error {
        exit(1);
    }

    if cli.lex || cli.parse {
        return;
    }

    let machine_target = back_end::setup_target();
    for m in &modules {
        if m.path.ends_with(".spc") {
            continue;
        }
        if let Err(e) = back_end::process_module(m.path, &m.ast, &lib, &cli, &machine_target) {
            eprintln!("Error processing module {}: {}", m.path, e);
            had_error = true;
        }
    }

    if had_error {
        exit(1);
    }
}
