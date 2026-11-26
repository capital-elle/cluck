use std::path::{Path, PathBuf};

use crate::{back_end, front_end, semantic, Cli};

/// A source file that's made it through lexing and parsing, paired with its path so later
/// phases (library building, codegen) can report which file they're working on.
struct ParsedFile {
    path: PathBuf,
    kind: SourceKind,
    ast: crate::parser::ast::Module,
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

/// Compilation failed; diagnostics have already been printed.
#[derive(Debug)]
pub struct CompilationFailed;

/// Compile sources and report only files emitted by this invocation.
pub fn compile(cli: &Cli) -> Result<Vec<back_end::EmittedFiles>, CompilationFailed> {
    if cli.files.is_empty() {
        println!("No files given.  Exiting...");
        return Ok(vec![]);
    }
    let mut modules = vec![];
    let mut had_error = false;

    for file in &cli.files {
        if cli.files.len() > 1 {
            println!("Processing file: {}", file.display());
        }
        match front_end::process_file(file, cli) {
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

    // Building the library resolves signatures, which is semantic analysis, so a parse-only run
    // stops before it.
    if cli.lex || cli.parse {
        return if had_error {
            Err(CompilationFailed)
        } else {
            Ok(vec![])
        };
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
        return Err(CompilationFailed);
    }

    let mut emitted = vec![];
    let machine_target = back_end::setup_target();
    for m in &modules {
        if m.kind == SourceKind::Spec {
            continue;
        }
        match back_end::process_module(&m.path, &m.ast, &lib, cli, &machine_target) {
            Ok(Some(files)) => emitted.push(files),
            Ok(None) => {}
            Err(e) => {
                eprintln!("Error processing module {}: {}", m.path.display(), e);
                had_error = true;
            }
        }
    }

    if had_error {
        return Err(CompilationFailed);
    }
    Ok(emitted)
}

/// Planned outputs for an implementation source, using the emission classification.
pub fn planned_outputs(path: &Path, assembly: bool) -> Option<back_end::EmittedFiles> {
    (SourceKind::from_path(path) == SourceKind::Impl).then(|| back_end::EmittedFiles {
        object: back_end::object_path(path),
        assembly: assembly.then(|| back_end::assembly_path(path)),
    })
}
