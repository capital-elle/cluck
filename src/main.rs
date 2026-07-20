use clap::Parser;

use std::path::{Path, PathBuf};
use std::process::exit;

use cluck::{back_end, front_end, semantic, Cli};

/// A source file that's made it through lexing and parsing, paired with its path so later
/// phases (library building, codegen) can report which file they're working on.
struct ParsedFile {
    path: PathBuf,
    kind: SourceKind,
    ast: cluck::parser::ast::Module,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceKind {
    Spec,
    Impl,
}

impl SourceKind {
    fn from_path(path: &Path) -> Self {
        if path.extension().is_some_and(|extension| extension == "spc") {
            Self::Spec
        } else {
            Self::Impl
        }
    }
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
            println!("Processing file: {}", file.display());
        }
        match front_end::process_file(file, &cli) {
            Ok(Some(ast)) => modules.push(ParsedFile {
                path: file.clone(),
                kind: SourceKind::from_path(file),
                ast,
            }),
            Ok(None) => continue,
            Err(e) => {
                eprintln!("Error processing {}: {}", file.display(), e);
                had_error = true;
            }
        }
    }

    let mut lib = semantic::library::Library::new();
    for m in &modules {
        let module_name = m.path.to_string_lossy();
        if let Err(e) = lib.process_module(&module_name, &m.ast) {
            eprintln!(
                "Error building library entry for {}: {}",
                m.path.display(),
                e
            );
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
        if m.kind == SourceKind::Spec {
            continue;
        }
        if let Err(e) = back_end::process_module(&m.path, &m.ast, &lib, &cli, &machine_target) {
            eprintln!("Error processing module {}: {}", m.path.display(), e);
            had_error = true;
        }
    }

    if had_error {
        exit(1);
    }
}
