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
    let mut token_stream = lex::TokenStream::from_spanned(all_tokens);
    let ast = parser::parse_module(&mut token_stream)?;
    if cli.dump_parse {
        println!("AST: {:#?}", ast);
    }
    Ok(Some(ast))
}

/// Validate a collection of token results, returning the spanned tokens or the first error.
fn validate_tokens(
    tokens: Vec<Result<lex::SpannedToken, lex::LexicalError>>,
) -> Result<Vec<lex::SpannedToken>, lex::LexicalError> {
    tokens.into_iter().collect()
}

/// Lex a source file into a vector of spanned tokens.
fn lex_file(file: &Path) -> Result<Vec<lex::SpannedToken>, CluckError> {
    let src = std::fs::read_to_string(file).map_err(|source| CluckError::Io {
        file: file.to_path_buf(),
        source,
    })?;
    let lexer = lex::token::lex_src(&src);
    let tokens = lexer
        .spanned()
        .map(|(result, range)| {
            let span = lex::SourceSpan::from_byte_range(&src, range);
            result
                .map(|token| lex::SpannedToken { token, span })
                .map_err(|error| error.at(span))
        })
        .collect();
    Ok(validate_tokens(tokens)?)
}
