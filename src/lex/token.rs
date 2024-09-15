use super::LexicalError;
use logos::Logos;

use std::fmt;
#[derive(Logos, Clone, Debug, PartialEq, Eq)]
#[logos(skip r"[ \t\n\f]+", error = LexicalError)]
/// A single token within a CLU program. The keywords are defined by the CLU specification
/// other punctuation, literals, and identifiers are defined there as well.  CLU is not
/// case-sensitive, so the regexes for the keywords specify their case insensitivity and the
/// identifiers are transformed into lower case.
pub enum Token {
    // Comments
    #[regex(r"%[^\n]*", logos::skip)]
    Comment,

    // Keywords
    #[regex("(?i)end")]
    End,
    #[regex("(?i)proc")]
    Proc,
    #[regex("(?i)return")]
    Return,
    #[regex("(?i)returns")]
    Returns,

    // Symbols
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,

    #[token(",")]
    Comma,

    #[token(";")]
    Semicolon,
    #[token(":")]
    Colon,

    #[token("=")]
    Equals,

    // Identifiers
    #[regex(r#"\d+\w+"#, |lex| Err(LexicalError::InvalidIdentifier(lex.slice().to_string())))]
    BadIdentifier(String),

    #[regex(r"[a-zA-Z_][a-zA-Z0-9_]*", |lex| lex.slice().to_string().to_ascii_lowercase())]
    Identifier(String),

    // Numbers
    #[regex(r"-?\d+", |lex| lex.slice().parse::<i64>().unwrap())]
    IntegerLiteral(i64),
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:?}", self)
    }
}

/// Create a Lexer object from a string.
pub fn lex_src(src: &str) -> logos::Lexer<'_, Token> {
    Token::lexer(src)
}

/// Transform a string into a vector of the tokens that it contains. If this generates an error then
/// the program will exit.  This includes lexical errors in the stream.  Because of that, this
/// method should only be used in tests, where we know that we should not have any errors.
pub fn lex_src_or_die(src: &str) -> Vec<Token> {
    let all_tokens: Vec<_> = lex_src(src).collect();
    all_tokens.into_iter().map(|t| t.unwrap()).collect()
}
