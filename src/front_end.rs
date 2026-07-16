//! Methods and functionality to support the front end of the compiler.

use crate::lex;
use crate::parser;

use std::process::exit;

pub fn process_file(file: &str, cli: &crate::Cli) -> Option<parser::ast::Module> {
    let all_tokens = lex_file(file);
    if cli.dump_lex {
        println!("Tokens: {:?}", all_tokens);
    }
    if cli.lex {
        exit(1)
    }
    let mut token_stream = lex::TokenStream::new(all_tokens);
    let ast = match parser::parse_module(&mut token_stream) {
        Ok(ast) => ast,
        Err(e) => {
            println!("Error parsing file: {}", file);
            println!("{:?}", e);
            return None;
        }
    };
    if cli.dump_parse {
        println!("AST: {:#?}", ast);
    }
    Some(ast)
}

fn validate_tokens(
    tokens: &[Result<lex::token::Token, lex::LexicalError>],
) -> Result<Vec<lex::token::Token>, Vec<lex::LexicalError>> {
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

fn lex_file(file: &str) -> Vec<lex::Token> {
    let src = std::fs::read_to_string(file).unwrap();
    let lexer = lex::token::lex_src(&src);
    let tokens: Vec<_> = lexer.collect();
    match validate_tokens(&tokens) {
        Ok(valid_tokens) => valid_tokens,
        Err(errors) => {
            println!("Errors found in processing phase.  Exiting...");
            for e in errors {
                println!("{:?}", e);
            }
            exit(1);
        }
    }
}
