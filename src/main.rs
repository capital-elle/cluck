use clap::{Parser, Subcommand};
use cluck::{Cli, OptLevel, driver, link::LinkOptions};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "cluck",
    version,
    about = "Compile and link CLU programs",
    args_conflicts_with_subcommands = true
)]
struct CommandLine {
    #[command(subcommand)]
    command: Option<Commands>,
    #[command(flatten)]
    compile: Cli,
}

#[derive(Subcommand)]
enum Commands {
    /// Compile CLU source files to object files without linking.
    Compile(Cli),
    /// Compile CLU source files and link an executable.
    Build {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Also emit assembly alongside object files.
        #[arg(long)]
        emit_assembly: bool,
        /// Set the LLVM optimization level.
        #[arg(
            short = 'O',
            long,
            value_name = "LEVEL",
            value_enum,
            default_value_t,
            overrides_with = "opt_level"
        )]
        opt_level: OptLevel,
        #[command(flatten)]
        options: LinkOptions,
    },
    /// Link object files into an executable.
    Link {
        #[arg(required = true)]
        objects: Vec<PathBuf>,
        #[command(flatten)]
        options: LinkOptions,
    },
}

fn main() {
    let cli = CommandLine::parse();
    if cli.command.is_none() {
        for path in &cli.compile.files {
            if ["build", "link", "compile", "help"]
                .iter()
                .any(|name| path.as_os_str() == *name)
            {
                let path = path.display();
                eprintln!(
                    "error: subcommands must precede their options; \
                     to compile a file named '{path}', use './{path}'"
                );
                std::process::exit(2);
            }
        }
    }
    let success = match cli.command {
        Some(Commands::Build {
            files,
            emit_assembly,
            opt_level,
            options,
        }) => {
            let result = build(files, emit_assembly, opt_level, options);
            if let Err(error) = &result {
                eprintln!("error: {error}");
            }
            result.is_ok()
        }
        Some(Commands::Link { objects, options }) => match options.link(&objects) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("error: {error}");
                false
            }
        },
        Some(Commands::Compile(options)) => driver::compile(&options).is_ok(),
        None => driver::compile(&cli.compile).is_ok(),
    };
    if !success {
        std::process::exit(1);
    }
}

fn build(
    files: Vec<PathBuf>,
    emit_assembly: bool,
    opt_level: OptLevel,
    options: LinkOptions,
) -> Result<(), String> {
    if files
        .iter()
        .any(|path| cluck::link::same_file(path, &options.output))
    {
        return Err("output must not overwrite a source file".into());
    }
    for outputs in files
        .iter()
        .filter_map(|path| driver::planned_outputs(path, emit_assembly))
    {
        if cluck::link::same_file(&outputs.object, &options.output) {
            return Err("output must not overwrite an object file".into());
        }
        if outputs
            .assembly
            .as_ref()
            .is_some_and(|path| cluck::link::same_file(path, &options.output))
        {
            return Err("output must not overwrite an assembly file".into());
        }
    }
    let compile = Cli {
        files,
        emit_assembly,
        opt_level,
        ..Cli::default()
    };
    let emitted =
        driver::compile(&compile).map_err(|_| "compilation failed; executable was not linked")?;
    if emitted.is_empty() {
        return Err("build requires at least one implementation source file".into());
    }
    if emitted
        .iter()
        .filter_map(|files| files.assembly.as_ref())
        .any(|path| cluck::link::same_file(path, &options.output))
    {
        return Err("output must not overwrite an assembly file".into());
    }
    let objects: Vec<_> = emitted.into_iter().map(|files| files.object).collect();
    options.link(&objects)
}
