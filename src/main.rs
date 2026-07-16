use clap::Parser;

use std::process::exit;

use cluck::{back_end, front_end, semantic, Cli};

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
        let ast = match front_end::process_file(file, &cli) {
            Some(value) => value,
            None => continue,
        };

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

    let machine_target = back_end::setup_target();
    for m in &modules {
        if m.0.ends_with(".spc") {
            continue;
        }
        back_end::process_module(m.0, &m.1, &lib, &cli, &machine_target)
    }
}
