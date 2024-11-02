use clap::Parser;

use std::process::exit;

mod back_end;
mod codegen;
mod front_end;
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
        let ast = match crate::front_end::process_file(file, &cli) {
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
