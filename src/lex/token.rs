//! Define CLU tokens, token categories, operator precedence, and source lexing.

use super::LexicalError;
use logos::Logos;

use std::fmt;

/// The data-free identity of a [`Token`].
///
/// Parser lookahead should compare this type instead of display strings so that
/// token expectations are checked by the compiler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Comment,
    End,
    Int,
    Real,
    Bool,
    Null,
    Char,
    String,
    Array,
    Proc,
    Return,
    Returns,
    LParen,
    RParen,
    LBracket,
    RBracket,
    If,
    Then,
    Else,
    ElseIf,
    While,
    Do,
    Break,
    Continue,
    Begin,
    Comma,
    Semicolon,
    Colon,
    Dollar,
    Assign,
    Equals,
    NotEquals,
    LessThan,
    GreaterThan,
    LessThanEqual,
    GreaterThanEqual,
    NotLessThan,
    NotGreaterThan,
    NotLessThanEqual,
    NotGreaterThanEqual,
    Power,
    Mul,
    Div,
    Remainder,
    Plus,
    Minus,
    Not,
    And,
    Cand,
    Or,
    Cor,
    BadIdentifier,
    Identifier,
    IntegerLiteral,
    RealLiteral,
    True,
    False,
    CharLiteral,
    StringLiteral,
    Nil,
    EndOfFile,
}

impl TokenKind {
    /// Return the canonical display text for this token kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            TokenKind::Comment => "comment",
            TokenKind::End => "end",
            TokenKind::Int => "int",
            TokenKind::Real => "real",
            TokenKind::Bool => "bool",
            TokenKind::Null => "null",
            TokenKind::Char => "char",
            TokenKind::String => "string",
            TokenKind::Array => "array",
            TokenKind::Proc => "proc",
            TokenKind::Return => "return",
            TokenKind::Returns => "returns",
            TokenKind::LParen => "(",
            TokenKind::RParen => ")",
            TokenKind::LBracket => "[",
            TokenKind::RBracket => "]",
            TokenKind::If => "if",
            TokenKind::Then => "then",
            TokenKind::Else => "else",
            TokenKind::ElseIf => "elseif",
            TokenKind::While => "while",
            TokenKind::Do => "do",
            TokenKind::Break => "break",
            TokenKind::Continue => "continue",
            TokenKind::Begin => "begin",
            TokenKind::Comma => ",",
            TokenKind::Semicolon => ";",
            TokenKind::Colon => ":",
            TokenKind::Dollar => "$",
            TokenKind::Assign => ":=",
            TokenKind::Equals => "=",
            TokenKind::NotEquals => "~=",
            TokenKind::LessThan => "<",
            TokenKind::GreaterThan => ">",
            TokenKind::LessThanEqual => "<=",
            TokenKind::GreaterThanEqual => ">=",
            TokenKind::NotLessThan => "~<",
            TokenKind::NotGreaterThan => "~>",
            TokenKind::NotLessThanEqual => "~<=",
            TokenKind::NotGreaterThanEqual => "~>=",
            TokenKind::Power => "**",
            TokenKind::Mul => "*",
            TokenKind::Div => "/",
            TokenKind::Remainder => "//",
            TokenKind::Plus => "+",
            TokenKind::Minus => "-",
            TokenKind::Not => "~",
            TokenKind::And => "&",
            TokenKind::Cand => "cand",
            TokenKind::Or => "|",
            TokenKind::Cor => "cor",
            TokenKind::BadIdentifier => "bad identifier",
            TokenKind::Identifier => "identifier",
            TokenKind::IntegerLiteral => "integer literal",
            TokenKind::RealLiteral => "real literal",
            TokenKind::True => "true",
            TokenKind::False => "false",
            TokenKind::CharLiteral => "char literal",
            TokenKind::StringLiteral => "string literal",
            TokenKind::Nil => "nil",
            TokenKind::EndOfFile => "end of file",
        }
    }
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Precedence {
    Minimum,
    Disjunction,
    Conjunction,
    Comparison,
    Additive,
    Multiplicative,
    Power,
    Maximum,
}

impl Precedence {
    /// Return the next-higher precedence level.
    pub const fn tighter(self) -> Self {
        match self {
            Self::Minimum => Self::Disjunction,
            Self::Disjunction => Self::Conjunction,
            Self::Conjunction => Self::Comparison,
            Self::Comparison => Self::Additive,
            Self::Additive => Self::Multiplicative,
            Self::Multiplicative => Self::Power,
            Self::Power | Self::Maximum => Self::Maximum,
        }
    }
}

#[derive(Logos, Clone, Debug, PartialEq)]
#[logos(skip r"[ \t\n\f]+", error = LexicalError)]
/// A single token within a CLU program. The keywords are defined by the CLU specification
/// other punctuation, literals, and identifiers are defined there as well.  CLU is not
/// case-sensitive, so the regexes for the keywords specify their case insensitivity and the
/// identifiers are transformed into lower case.
pub enum Token {
    // Comments
    #[regex(r"%[^\n]*", logos::skip, allow_greedy = true)]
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

    // Loops
    #[regex("(?i)while")]
    While,
    #[regex("(?i)do")]
    Do,
    #[regex("(?i)break")]
    Break,
    #[regex("(?i)continue")]
    Continue,

    // Blocks
    #[regex("(?i)begin")]
    Begin,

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
    #[regex(r"\d+", |lex| lex.slice().parse::<i64>().map_err(|_| LexicalError::InvalidToken))]
    IntegerLiteral(i64),
    // `priority` breaks the tie with `BadIdentifier` for inputs like "123e5": both patterns
    // match the same span, but a digit sequence followed by a valid exponent is a real
    // literal, not a malformed identifier.
    #[regex(
        r"[0-9]+\.[0-9]*(?:[eE][-+]?[0-9]+)?|\.[0-9]+(?:[eE][-+]?[0-9]+)?|[0-9]+[eE][-+]?[0-9]+",
        |lex| lex.slice().parse::<f64>().map_err(|_| LexicalError::InvalidToken),
        priority = 5
    )]
    RealLiteral(f64),

    // Boolean literals
    #[regex("(?i)true")]
    True,
    #[regex("(?i)false")]
    False,

    // Character and String literals
    //
    // Each literal holds plain characters or escape sequences. A plain
    // character must be printing ASCII: space through `~` (octal 40 to 176).
    // Tabs, newlines, other control characters, DEL, and non-ASCII characters
    // must be written as escapes instead.
    //
    // A plain char also cannot be `'` or `\`, so its class is space to `&`,
    // `(` to `[`, and `]` to `~`. A plain string character cannot be `"` or
    // `\`, so its class is space, `!`, `#` to `[`, and `]` to `~`.
    //
    // An escape is a backslash followed by a quote, a backslash, one of the
    // letters n t p b r v in either case, or exactly three octal digits.
    //
    // A CLU char is one byte, so an octal escape can go up to `\377`. A byte
    // is stored as the Rust char with the same code point (U+0000 to U+00FF).
    // Each char in a string literal is therefore one byte, not UTF-8 text:
    // `"\303\251"` holds two chars, and codegen must emit each as one byte.
    #[regex(r#"'([ -&(-\[\]-~]|\\['"\\nNtTpPbBrRvV]|\\[0-7]{3})'"#, extract_char)]
    CharLiteral(char),
    #[regex(r#""([ !#-\[\]-~]|\\['"\\nNtTpPbBrRvV]|\\[0-7]{3})*""#, extract_string)]
    StringLiteral(String),

    #[regex("(?i)nil")]
    Nil,

    // This represents and EOF in contexts that don't use Lexical Errors.
    EndOfFile,
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        // Value-carrying variants render their lexeme so error messages stay
        // concrete (e.g. "unexpected token foo" rather than "unexpected token
        // identifier"). Variants without associated data fall back to the
        // kind-only text.
        match self {
            Token::BadIdentifier(s) | Token::Identifier(s) => f.write_str(s),
            Token::IntegerLiteral(n) => write!(f, "{n}"),
            Token::RealLiteral(n) => write!(f, "{n}"),
            Token::CharLiteral(c) => {
                f.write_str("'")?;
                write_escaped(f, *c, '\'')?;
                f.write_str("'")
            }
            Token::StringLiteral(s) => {
                f.write_str("\"")?;
                for c in s.chars() {
                    write_escaped(f, c, '"')?;
                }
                f.write_str("\"")
            }
            _ => f.write_str(self.token_text()),
        }
    }
}

impl Token {
    /// Return the kind of this token, discarding any associated value.
    pub fn kind(&self) -> TokenKind {
        match self {
            Token::Comment => TokenKind::Comment,
            Token::End => TokenKind::End,
            Token::Int => TokenKind::Int,
            Token::Real => TokenKind::Real,
            Token::Bool => TokenKind::Bool,
            Token::Null => TokenKind::Null,
            Token::Char => TokenKind::Char,
            Token::String => TokenKind::String,
            Token::Array => TokenKind::Array,
            Token::Proc => TokenKind::Proc,
            Token::Return => TokenKind::Return,
            Token::Returns => TokenKind::Returns,
            Token::LParen => TokenKind::LParen,
            Token::RParen => TokenKind::RParen,
            Token::LBracket => TokenKind::LBracket,
            Token::RBracket => TokenKind::RBracket,
            Token::If => TokenKind::If,
            Token::Then => TokenKind::Then,
            Token::Else => TokenKind::Else,
            Token::ElseIf => TokenKind::ElseIf,
            Token::While => TokenKind::While,
            Token::Do => TokenKind::Do,
            Token::Break => TokenKind::Break,
            Token::Continue => TokenKind::Continue,
            Token::Begin => TokenKind::Begin,
            Token::Comma => TokenKind::Comma,
            Token::Semicolon => TokenKind::Semicolon,
            Token::Colon => TokenKind::Colon,
            Token::Dollar => TokenKind::Dollar,
            Token::Assign => TokenKind::Assign,
            Token::Equals => TokenKind::Equals,
            Token::NotEquals => TokenKind::NotEquals,
            Token::LessThan => TokenKind::LessThan,
            Token::GreaterThan => TokenKind::GreaterThan,
            Token::LessThanEqual => TokenKind::LessThanEqual,
            Token::GreaterThanEqual => TokenKind::GreaterThanEqual,
            Token::NotLessThan => TokenKind::NotLessThan,
            Token::NotGreaterThan => TokenKind::NotGreaterThan,
            Token::NotLessThanEqual => TokenKind::NotLessThanEqual,
            Token::NotGreaterThanEqual => TokenKind::NotGreaterThanEqual,
            Token::Power => TokenKind::Power,
            Token::Mul => TokenKind::Mul,
            Token::Div => TokenKind::Div,
            Token::Remainder => TokenKind::Remainder,
            Token::Plus => TokenKind::Plus,
            Token::Minus => TokenKind::Minus,
            Token::Not => TokenKind::Not,
            Token::And => TokenKind::And,
            Token::Cand => TokenKind::Cand,
            Token::Or => TokenKind::Or,
            Token::Cor => TokenKind::Cor,
            Token::BadIdentifier(_) => TokenKind::BadIdentifier,
            Token::Identifier(_) => TokenKind::Identifier,
            Token::IntegerLiteral(_) => TokenKind::IntegerLiteral,
            Token::RealLiteral(_) => TokenKind::RealLiteral,
            Token::True => TokenKind::True,
            Token::False => TokenKind::False,
            Token::CharLiteral(_) => TokenKind::CharLiteral,
            Token::StringLiteral(_) => TokenKind::StringLiteral,
            Token::Nil => TokenKind::Nil,
            Token::EndOfFile => TokenKind::EndOfFile,
        }
    }

    /// Return the canonical display text for this token's kind.
    pub fn token_text(&self) -> &'static str {
        self.kind().as_str()
    }

    /// Return the operator precedence of this token, if it is a binary operator.
    pub(crate) fn precedence(&self) -> Option<Precedence> {
        match self {
            Token::Power => Some(Precedence::Power),
            Token::Mul | Token::Div | Token::Remainder => Some(Precedence::Multiplicative),
            Token::Plus | Token::Minus => Some(Precedence::Additive),
            Token::Equals
            | Token::NotEquals
            | Token::GreaterThan
            | Token::GreaterThanEqual
            | Token::LessThan
            | Token::LessThanEqual
            | Token::NotGreaterThan
            | Token::NotLessThan
            | Token::NotGreaterThanEqual
            | Token::NotLessThanEqual => Some(Precedence::Comparison),
            Token::And | Token::Cand => Some(Precedence::Conjunction),
            Token::Or | Token::Cor => Some(Precedence::Disjunction),
            _ => None,
        }
    }

    /// Returns `true` if this token is a binary operator.
    pub fn is_bin_op(&self) -> bool {
        self.precedence().is_some()
    }
}

/// Write one char of a char or string literal as CLU source, so that diagnostics show the escape
/// the programmer wrote rather than the raw byte. `quote` is the literal's delimiter.
fn write_escaped(f: &mut fmt::Formatter, c: char, quote: char) -> fmt::Result {
    match c {
        '\\' => f.write_str("\\\\"),
        '\n' => f.write_str("\\n"),
        '\t' => f.write_str("\\t"),
        '\x0C' => f.write_str("\\p"),
        '\x08' => f.write_str("\\b"),
        '\r' => f.write_str("\\r"),
        '\x0B' => f.write_str("\\v"),
        _ if c == quote => write!(f, "\\{c}"),
        ' '..='~' => write!(f, "{c}"),
        _ => write!(f, "\\{:03o}", u32::from(c)),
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

/// Returns `true` if the string is a `\` followed by exactly 3 octal digits, e.g. `\101`.
fn is_octal_escape(s: &str) -> bool {
    s.strip_prefix('\\')
        .is_some_and(|rest| rest.len() == 3 && rest.chars().all(|c| c.is_digit(8)))
}

/// Extract a character literal from the lexer, handling escape sequences.
fn extract_char(lex: &mut logos::Lexer<Token>) -> Result<char, LexicalError> {
    // remove the open and close single quotes from the literal.
    let mut chars = lex.slice().chars();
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
            if is_octal_escape(char_as_string.as_str()) {
                let mut chars = char_as_string.chars();
                chars.next();
                let code_point_str: String = chars.collect();
                u8::from_str_radix(&code_point_str, 8)
                    .map(char::from)
                    .map_err(|_| LexicalError::InvalidToken)
            } else {
                Ok(char_as_string.chars().next().unwrap())
            }
        }
    }
}

/// Extract a string literal from the lexer, handling escape sequences.
fn extract_string(lex: &mut logos::Lexer<Token>) -> Result<String, LexicalError> {
    // remove the open and close quotes from the literal.
    let mut chars = lex.slice().chars();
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
                    '0'..='7' => {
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
                        let byte = u8::from_str_radix(char_code.as_str(), 8)
                            .map_err(|_| LexicalError::InvalidToken)?;
                        str.push(char::from(byte));
                    }
                    _ => return Err(LexicalError::InvalidToken),
                }
            }
            _ => str.push(ch),
        };
    }
    Ok(str)
}
