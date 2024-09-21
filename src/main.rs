use clap::Parser;
use std::process::exit;

mod lex;
mod parser;

#[derive(Parser, Debug)]
#[command(name = "cluck", version = "0.1.0")]
struct Cli {
    /// Stop the compiler after the lexing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub lex: bool,
    /// Whether we should dump the tokens to the console.
    #[arg(short, long, hide = true)]
    pub dump_lex: bool,
    pub files: Vec<String>,
}

fn main() {
    let cli = Cli::parse();
    if cli.files.is_empty() {
        println!("No files given.  Exiting...");
        exit(0);
    }

    println!("{:?}", &cli.files);
}
