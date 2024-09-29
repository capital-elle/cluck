use clap::Parser;
use codegen::CodeGen;
use lex::LexicalError;
use lex::Token;
use std::process::exit;

use crate::lex::token;
mod codegen;
mod lex;
mod parser;

#[derive(Parser, Debug)]
#[command(name = "cluck", version = "0.1.0")]
struct Cli {
    /// Stop the compiler after the lexing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub lex: bool,
    /// Stop the compiler after the parsing phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub parse: bool,
    /// Stop the compiler after the codegen phase.
    #[arg(short, long, group = "debug_phase", hide = true)]
    pub codegen: bool,
    /// Whether we should dump the tokens to the console.
    #[arg(long("dl"), hide = true)]
    pub dump_lex: bool,
    /// Whether we should dump the parse tree to the console.
    #[arg(long("dp"), hide = true)]
    pub dump_parse: bool,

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

        if cli.parse {
            continue;
        }
        // we're going to store the modules for another pass because eventually we're going
        // to need to merge specs before going on to the codegen phase.
        modules.push((file, ast));
    }

    for m in &modules {
        println!("Module: {:?}", m);
        let llvm_ctx = inkwell::context::Context::create();
        let codegen_ctx = codegen::CodeGenContext::new(&llvm_ctx);
        m.1.codegen(&codegen_ctx).expect("msg");
        println!("Assembly is: {:?}", codegen_ctx.get_ir());
    }
    println!("{:?}", &cli.files);
}
