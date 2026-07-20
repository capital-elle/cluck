//! Methods and functionality to support the front end of the compiler.

use crate::error::CluckError;
use crate::lex;
use crate::parser;
use std::path::Path;

/// Process a single source file through lexing and parsing. Returns `Ok(None)` if the CLI asked
/// to stop after the lexing phase (`--lex`), rather than an error, since that's not a failure.
pub fn process_file(
    file: &Path,
    cli: &crate::Cli,
) -> Result<Option<parser::ast::Module>, CluckError> {
    let all_tokens = lex_file(file)?;
    if cli.dump_lex {
        println!("Tokens: {:?}", all_tokens);
    }
    if cli.lex {
        return Ok(None);
    }
    let mut token_stream = lex::TokenStream::new(all_tokens);
    let ast = parser::parse_module(&mut token_stream)?;
    if cli.dump_parse {
        println!("AST: {:#?}", ast);
    }
    Ok(Some(ast))
}

fn validate_tokens(
    tokens: Vec<Result<lex::token::Token, lex::LexicalError>>,
) -> Result<Vec<lex::token::Token>, lex::LexicalError> {
    tokens.into_iter().collect()
}

fn lex_file(file: &Path) -> Result<Vec<lex::Token>, CluckError> {
    let src = std::fs::read_to_string(file).map_err(|source| CluckError::Io {
        file: file.to_path_buf(),
        source,
    })?;
    let lexer = lex::token::lex_src(&src);
    let tokens: Vec<_> = lexer.collect();
    Ok(validate_tokens(tokens)?)
}
