use super::LexicalError;
use logos::Logos;
use regex::Regex;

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
    #[regex("(?i)null")]
    Null,
    #[regex("(?i)char")]
    Char,
    #[regex("(?i)string")]
    String,
    #[regex("(?i)array")]
    Array,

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
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,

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

    #[token("$")]
    Dollar,

    #[token(":=")]
    Assign,

    #[token("=")]
    Equals,
    #[token("~=")]
    NotEquals,
    #[token("<")]
    LessThan,
    #[token(">")]
    GreaterThan,
    #[token("<=")]
    LessThanEqual,
    #[token(">=")]
    GreaterThanEqual,
    #[token("~<")]
    NotLessThan,
    #[token("~>")]
    NotGreaterThan,
    #[token("~<=")]
    NotLessThanEqual,
    #[token("~>=")]
    NotGreaterThanEqual,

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

    #[token("&")]
    And,
    #[regex("(?i)cand")]
    Cand,
    #[token("|")]
    Or,
    #[regex("(?i)cor")]
    Cor,

    // Identifiers
    /// This only exists so that we can fail tokenization on identifiers that start with a number.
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

    // Character and String literals
    #[regex(
        r#"(?i)'(.|\\'|\\"|\\\\|\\n|\\t|\\p|\\b|\\r|\\v|\\\d\d\d)'"#,
        extract_char
    )]
    CharLiteral(char),
    #[regex(
        r#""([^"\\]|(\\'|\\"|\\\\|\\n|\\t|\\p|\\b|\\r|\\v|\\\d\d\d))*""#,
        extract_string
    )]
    StringLiteral(String),

    #[regex("(?i)nil")]
    Nil,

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
            Token::Array => "array".to_owned(),
            Token::Proc => "proc".to_owned(),
            Token::Return => "return".to_owned(),
            Token::Returns => "returns".to_owned(),
            Token::LParen => "(".to_owned(),
            Token::RParen => ")".to_owned(),
            Token::LBracket => "[".to_owned(),
            Token::RBracket => "]".to_owned(),
            Token::Comma => ",".to_owned(),
            Token::Semicolon => ";".to_owned(),
            Token::Colon => ":".to_owned(),
            Token::Dollar => "$".to_owned(),
            Token::Equals => "=".to_owned(),
            Token::NotEquals => "~=".to_owned(),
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
            Token::LessThanEqual => "<=".to_owned(),
            Token::GreaterThanEqual => ">=".to_owned(),
            Token::NotGreaterThan => "~>".to_owned(),
            Token::NotLessThan => "~<".to_owned(),
            Token::NotLessThanEqual => "~<=".to_owned(),
            Token::NotGreaterThanEqual => "~>=".to_owned(),
            Token::If => "if".to_owned(),
            Token::Then => "then".to_owned(),
            Token::Else => "else".to_owned(),
            Token::ElseIf => "elseif".to_owned(),
            Token::Bool => "bool".to_owned(),
            Token::True => "true".to_owned(),
            Token::False => "false".to_owned(),
            Token::And => "&".to_owned(),
            Token::Or => "|".to_owned(),
            Token::Cand => "cand".to_owned(),
            Token::Cor => "cor".to_owned(),
            Token::Null => "null".to_owned(),
            Token::Nil => "nil".to_owned(),
            Token::Char => "char".to_owned(),
            Token::CharLiteral(_) => "char literal".to_owned(),
            Token::String => "string".to_owned(),
            Token::StringLiteral(_) => "string literal".to_owned(),
        }
    }

    pub fn precedence(&self) -> usize {
        match self {
            Token::Power => 60,
            Token::Mul | Token::Div | Token::Remainder => 50,
            Token::Plus | Token::Minus => 40,
            Token::Equals
            | Token::NotEquals
            | Token::GreaterThan
            | Token::GreaterThanEqual
            | Token::LessThan
            | Token::LessThanEqual
            | Token::NotGreaterThan
            | Token::NotLessThan
            | Token::NotGreaterThanEqual
            | Token::NotLessThanEqual => 30,
            Token::And | Token::Cand => 20,
            Token::Or | Token::Cor => 10,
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
            | Token::NotEquals
            | Token::LessThan
            | Token::LessThanEqual
            | Token::GreaterThan
            | Token::GreaterThanEqual
            | Token::NotGreaterThan
            | Token::NotLessThan
            | Token::NotGreaterThanEqual
            | Token::NotLessThanEqual
            | Token::And
            | Token::Or
            | Token::Cand
            | Token::Cor => true,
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

fn extract_char(lex: &mut logos::Lexer<Token>) -> Result<char, LexicalError> {
    // remove the open and close single quotes from the literal.
    let token = lex.slice().to_string();

    let mut chars = token.chars();
    chars.next();
    chars.next_back();
    let char_as_string: String = chars.collect();
    match char_as_string.as_str() {
        "\\'" => Ok('\''),
        "\\\"" => Ok('\"'),
        "\\\\" => Ok('\\'),
        "\\n" | "\\N" => Ok('\n'),
        "\\t" | "\\T" => Ok('\t'),
        "\\p" | "\\P" => Ok('\x0C'),
        "\\b" | "\\B" => Ok('\x08'),
        "\\r" | "\\R" => Ok('\r'),
        "\\v" | "\\V" => Ok('\x0B'),
        _ => {
            let re = Regex::new(r"\\\d\d\d").unwrap();
            if re.is_match(char_as_string.as_str()) {
                let mut chars = char_as_string.chars();
                chars.next();
                let code_point_str: String = chars.collect();
                let code_point = u8::from_str_radix(&code_point_str, 8);
                if code_point.is_ok() {
                    let ascii_code = code_point.unwrap();
                    if ascii_code > 127 {
                        return Err(LexicalError::InvalidToken);
                    } else {
                        return Ok(char::from_u32(ascii_code.into()).unwrap());
                    }
                }
                Err(LexicalError::InvalidToken)
            } else {
                Ok(char_as_string.chars().next().unwrap())
            }
        }
    }
}

fn extract_string(lex: &mut logos::Lexer<Token>) -> Result<String, LexicalError> {
    // remove the open and close quotes from the literal.
    let token = lex.slice().to_string();
    let mut chars = token.chars();
    chars.next();
    chars.next_back();
    let mut str: String = String::from("");
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let next = chars.next().unwrap();
                match next {
                    '\'' => str.push('\''),
                    '\"' => str.push('\"'),
                    '\\' => str.push('\\'),
                    'n' | 'N' => str.push('\n'),
                    't' | 'T' => str.push('\t'),
                    'p' | 'P' => str.push('\x0C'),
                    'b' | 'B' => str.push('\x08'),
                    'r' | 'R' => str.push('\r'),
                    'v' | 'V' => str.push('\x0B'),
                    '0' | '1' => {
                        let mut char_code = String::from(next);
                        let ch1 = chars.next();
                        let ch2 = chars.next();
                        match (ch1, ch2) {
                            (Some(c1), Some(c2)) => {
                                char_code.push(c1);
                                char_code.push(c2);
                            }
                            _ => return Err(LexicalError::InvalidToken),
                        }
                        let code_point = u32::from_str_radix(char_code.as_str(), 8).unwrap();
                        if code_point > 127 {
                            return Err(LexicalError::InvalidToken);
                        }
                        let decoded_char = char::from_u32(code_point).unwrap();
                        str.push(decoded_char);
                    }
                    _ => return Err(LexicalError::InvalidToken),
                }
            }
            _ => str.push(ch),
        };
    }
    Ok(str)
}
