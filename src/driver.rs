use std::path::{Path, PathBuf};

use crate::{Cli, back_end, front_end, semantic};

/// A source file that's made it through lexing and parsing, paired with its path so later
/// phases (library building, codegen) can report which file they're working on.
struct ParsedFile {
    path: PathBuf,
    kind: SourceKind,
    ast: crate::parser::ast::Module,
}

/// An equate file that's made it through lexing and parsing.
struct ParsedEquateFile {
    path: PathBuf,
    equates: Vec<crate::parser::ast::SpannedEquate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceKind {
    Spec,
    Impl,
    Equates,
}

impl SourceKind {
    fn from_path(path: &Path) -> Self {
        match path.extension().and_then(|extension| extension.to_str()) {
            Some("spc") => Self::Spec,
            Some("equ") => Self::Equates,
            _ => Self::Impl,
        }
    }
}

/// Unwrap a front-end result, printing its error.
fn parsed_or_report<T>(
    file: &Path,
    result: Result<Option<T>, crate::CluckError>,
    had_error: &mut bool,
) -> Option<T> {
    result.unwrap_or_else(|e| {
        if let crate::CluckError::Parse(errors) = e {
            for error in &errors {
                eprintln!("Error processing {}: parse error: {error}", file.display());
            }
            if errors.len() == crate::parser::MAX_ERRORS_PER_FILE {
                eprintln!(
                    "{}: stopped after {} errors; there may be more.",
                    file.display(),
                    errors.len()
                );
            }
        } else {
            eprintln!("Error processing {}: {}", file.display(), e);
        }
        *had_error = true;
        None
    })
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
    let mut equate_files = vec![];
    let mut had_error = false;

    for file in &cli.files {
        if cli.files.len() > 1 {
            println!("Processing file: {}", file.display());
        }
        let path = file.clone();
        match SourceKind::from_path(file) {
            SourceKind::Equates => {
                let result = front_end::process_equate_file(file, cli);
                if let Some(equates) = parsed_or_report(file, result, &mut had_error) {
                    equate_files.push(ParsedEquateFile { path, equates });
                }
            }
            kind => {
                let result = front_end::process_file(file, cli);
                if let Some(ast) = parsed_or_report(file, result, &mut had_error) {
                    modules.push(ParsedFile { path, kind, ast });
                }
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

    // Registering against an incomplete set of definitions can invent undefined names.
    if had_error {
        eprintln!("Stopped before type checking; there may be more errors.");
        return Err(CompilationFailed);
    }

    let mut lib = semantic::library::Library::for_modules(modules.iter().map(|m| &m.ast));
    for file in &equate_files {
        if let Err(e) = lib.process_equate_file(&file.equates) {
            eprintln!(
                "Error building library entry for {}: {}",
                file.path.display(),
                e
            );
            return Err(CompilationFailed);
        }
    }
    // Every cluster's name is added before any signature is resolved, so a signature can name a
    // cluster from a module that comes later on the command line.
    let mut sources = vec![];
    for m in &modules {
        match lib.declare_clusters(&m.path.to_string_lossy(), &m.ast) {
            Ok(()) => sources.push((m.path.to_string_lossy(), &m.ast)),
            Err(e) => {
                eprintln!(
                    "Error building library entry for {}: {}",
                    m.path.display(),
                    e
                );
                had_error = true;
            }
        }
    }
    for (path, ast) in &sources {
        if let Err(e) = lib.register(path, ast, &sources) {
            eprintln!("Error building library entry for {path}: {e}");
            had_error = true;
        }
    }

    if cli.dump_lib {
        println!("Library: {:#?}", lib);
    }

    if had_error {
        return Err(CompilationFailed);
    }

    // Analysis evaluates the constant equates that registration defers, but a spec file is
    // never analyzed. This waits until every module is registered, since a constant can name a
    // routine from any of them.
    for m in modules.iter().filter(|m| m.kind == SourceKind::Spec) {
        if let Err(e) = lib.check_constant_equates(&m.ast) {
            eprintln!(
                "Error building library entry for {}: {}",
                m.path.display(),
                e
            );
            had_error = true;
        }
    }
    if had_error {
        return Err(CompilationFailed);
    }

    let mut emitted = vec![];
    let machine_target = back_end::setup_target_with_opt_level(cli.opt_level);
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
