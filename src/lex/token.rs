use super::LexicalError;
use logos::Logos;

use std::fmt;
#[allow(dead_code)]
#[derive(Logos, Clone, Debug, PartialEq)]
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

    // Types
    #[regex("(?i)int")]
    Int,
    #[regex("(?i)real")]
    Real,
    #[regex("(?i)bool")]
    Bool,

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

    // Conditionals
    #[regex("(?i)if")]
    If,
    #[regex("(?i)then")]
    Then,
    #[regex("(?i)else")]
    Else,
    #[regex("(?i)elseif")]
    ElseIf,

    #[token(",")]
    Comma,

    #[token(";")]
    Semicolon,
    #[token(":")]
    Colon,

    #[token(":=")]
    Assign,

    #[token("=")]
    Equals,
    #[token("<")]
    LessThan,
    #[token(">")]
    GreaterThan,

    // Operators
    #[token("**")]
    Power,
    #[token("*")]
    Mul,
    #[token("/")]
    Div,
    #[token("//")]
    Remainder,

    #[token("+")]
    Plus,
    #[token("-")]
    Minus,

    #[token("~")]
    Not,

    // Identifiers
    #[regex(r#"\d+[a-zA-Z_]\w*"#, |lex| Err(LexicalError::InvalidIdentifier(lex.slice().to_string())))]
    BadIdentifier(String),

    #[regex(r"[a-zA-Z_][a-zA-Z0-9_]*", |lex| lex.slice().to_string().to_ascii_lowercase())]
    Identifier(String),

    // Numbers
    #[regex(r"\d+", |lex| lex.slice().parse::<i64>().unwrap())]
    IntegerLiteral(i64),
    #[regex(r"[0-9]*\.?([0-9]*([eE][-+]?[0-9]+)?)?", |lex| lex.slice().parse::<f64>().unwrap())]
    RealLiteral(f64),

    // Boolean literals
    #[regex("(?i)true")]
    True,
    #[regex("(?i)false")]
    False,

    // This represents and EOF in contexts that don't use Lexical Errors.
    EndOfFile,
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:?}", self)
    }
}

impl Token {
    pub fn token_text(&self) -> String {
        match self {
            Token::End => "end".to_owned(),
            Token::Int => "int".to_owned(),
            Token::Real => "real".to_owned(),
            Token::Proc => "proc".to_owned(),
            Token::Return => "return".to_owned(),
            Token::Returns => "returns".to_owned(),
            Token::LParen => "(".to_owned(),
            Token::RParen => ")".to_owned(),
            Token::Comma => ",".to_owned(),
            Token::Semicolon => ";".to_owned(),
            Token::Colon => ":".to_owned(),
            Token::Equals => "=".to_owned(),
            Token::Identifier { .. } => "identifier".to_owned(),
            Token::IntegerLiteral { .. } => "integer literal".to_owned(),
            Token::RealLiteral { .. } => "real literal".to_owned(),
            Token::Comment => "comment".to_owned(),
            Token::BadIdentifier { .. } => "bad identifier".to_owned(),
            Token::EndOfFile => "end of file".to_owned(),
            Token::Power => "**".to_owned(),
            Token::Mul => "*".to_owned(),
            Token::Div => "/".to_owned(),
            Token::Remainder => "//".to_owned(),
            Token::Plus => "+".to_owned(),
            Token::Minus => "-".to_owned(),
            Token::Not => "~".to_owned(),
            Token::Assign => ":=".to_owned(),
            Token::LessThan => "<".to_owned(),
            Token::GreaterThan => ">".to_owned(),
            Token::If => "if".to_owned(),
            Token::Then => "then".to_owned(),
            Token::Else => "else".to_owned(),
            Token::ElseIf => "elseif".to_owned(),
            Token::Bool => "bool".to_owned(),
            Token::True => "true".to_owned(),
            Token::False => "false".to_owned(),
        }
    }

    pub fn precedence(&self) -> usize {
        match self {
            Token::Power => 60,
            Token::Mul | Token::Div | Token::Remainder => 50,
            Token::Plus | Token::Minus => 40,
            Token::Equals | Token::GreaterThan | Token::LessThan => 30,
            _ => 0,
        }
    }

    pub fn is_bin_op(&self) -> bool {
        match self {
            Token::Power
            | Token::Mul
            | Token::Div
            | Token::Remainder
            | Token::Plus
            | Token::Minus
            | Token::Equals
            | Token::LessThan
            | Token::GreaterThan => true,
            _ => false,
        }
    }
}

/// Create a Lexer object from a string.
pub fn lex_src(src: &str) -> logos::Lexer<'_, Token> {
    Token::lexer(src)
}

/// Transform a string into a vector of the tokens that it contains. If this generates an error then
/// the program will exit.  This includes lexical errors in the stream.  Because of that, this
/// method should only be used in tests, where we know that we should not have any errors.
#[allow(dead_code)]
pub fn lex_src_or_die(src: &str) -> Vec<Token> {
    let all_tokens: Vec<_> = lex_src(src).collect();
    all_tokens.into_iter().map(|t| t.unwrap()).collect()
}
