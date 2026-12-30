//! The top-level error type for the compiler. Every phase (lex, parse, semantic analysis,
//! library building, codegen) returns its own error type internally; this wraps them into one
//! type so `main` is the only place that decides how to print and exit.

use std::fmt;
use std::path::PathBuf;

use crate::codegen::CodeGenError;
use crate::lex::{LexicalError, SourceSpan};
use crate::parser::ParseError;
use crate::semantic::error::SemanticError;
use crate::semantic::library::LibraryError;

pub(crate) trait ResultExt {
    fn at(self, span: Option<SourceSpan>) -> Self;
}

impl<T> ResultExt for Result<T, ParseError> {
    fn at(self, span: Option<SourceSpan>) -> Self {
        self.map_err(|error| error.at(span))
    }
}

impl<T> ResultExt for Result<T, SemanticError> {
    fn at(self, span: Option<SourceSpan>) -> Self {
        self.map_err(|error| error.at(span))
    }
}

#[derive(Debug)]
pub enum CluckError {
    /// Reading a source file failed.
    Io {
        file: PathBuf,
        source: std::io::Error,
    },
    Lex(LexicalError),
    Parse(Vec<ParseError>),
    Semantic(SemanticError),
    Library(LibraryError),
    CodeGen(CodeGenError),
}

impl fmt::Display for CluckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CluckError::Io { file, source } => {
                write!(f, "failed to read '{}': {source}", file.display())
            }
            CluckError::Lex(e) => write!(f, "lexical error: {e}"),
            CluckError::Parse(errors) => {
                for (i, error) in errors.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "parse error: {error}")?;
                }
                Ok(())
            }
            CluckError::Semantic(e) => write!(f, "semantic error: {e}"),
            CluckError::Library(e) => write!(f, "library error: {e}"),
            CluckError::CodeGen(e) => write!(f, "code generation error: {e}"),
        }
    }
}

impl std::error::Error for CluckError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CluckError::Io { source, .. } => Some(source),
            CluckError::Lex(e) => Some(e),
            CluckError::Parse(e) => e.first().map(|e| e as _),
            CluckError::Semantic(e) => Some(e),
            CluckError::Library(e) => Some(e),
            CluckError::CodeGen(e) => Some(e),
        }
    }
}

impl From<LexicalError> for CluckError {
    fn from(e: LexicalError) -> Self {
        CluckError::Lex(e)
    }
}

impl From<Vec<ParseError>> for CluckError {
    fn from(e: Vec<ParseError>) -> Self {
        CluckError::Parse(e)
    }
}

impl From<SemanticError> for CluckError {
    fn from(e: SemanticError) -> Self {
        CluckError::Semantic(e)
    }
}

impl From<LibraryError> for CluckError {
    fn from(e: LibraryError) -> Self {
        CluckError::Library(e)
    }
}

impl From<CodeGenError> for CluckError {
    fn from(e: CodeGenError) -> Self {
        CluckError::CodeGen(e)
    }
}
