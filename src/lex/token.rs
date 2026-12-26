//! Define CLU tokens, token categories, operator precedence, and source lexing.

use super::literal::{CluChar, CluReal, CluString};
use super::{LexicalError, SourceSpan};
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
    Any,
    Array,
    Sequence,
    Record,
    Oneof,
    Variant,
    Struct,
    Proc,
    Type,
    Proctype,
    Itertype,
    Iter,
    Return,
    Returns,
    Yield,
    Yields,
    Signal,
    Signals,
    Except,
    When,
    Where,
    Has,
    Others,
    Resignal,
    Exit,
    Own,
    Cluster,
    Is,
    Rep,
    Cvt,
    Up,
    Down,
    Force,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    If,
    Then,
    Else,
    ElseIf,
    Tagcase,
    Tag,
    While,
    For,
    In,
    Do,
    Break,
    Continue,
    Begin,
    Comma,
    Semicolon,
    Colon,
    Dot,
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
    Concat,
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
            TokenKind::Any => "any",
            TokenKind::Array => "array",
            TokenKind::Sequence => "sequence",
            TokenKind::Record => "record",
            TokenKind::Oneof => "oneof",
            TokenKind::Variant => "variant",
            TokenKind::Struct => "struct",
            TokenKind::Proc => "proc",
            TokenKind::Type => "type",
            TokenKind::Proctype => "proctype",
            TokenKind::Itertype => "itertype",
            TokenKind::Iter => "iter",
            TokenKind::Return => "return",
            TokenKind::Returns => "returns",
            TokenKind::Yield => "yield",
            TokenKind::Yields => "yields",
            TokenKind::Signal => "signal",
            TokenKind::Signals => "signals",
            TokenKind::Except => "except",
            TokenKind::When => "when",
            TokenKind::Where => "where",
            TokenKind::Has => "has",
            TokenKind::Others => "others",
            TokenKind::Resignal => "resignal",
            TokenKind::Exit => "exit",
            TokenKind::Own => "own",
            TokenKind::Cluster => "cluster",
            TokenKind::Is => "is",
            TokenKind::Rep => "rep",
            TokenKind::Cvt => "cvt",
            TokenKind::Up => "up",
            TokenKind::Down => "down",
            TokenKind::Force => "force",
            TokenKind::LParen => "(",
            TokenKind::RParen => ")",
            TokenKind::LBracket => "[",
            TokenKind::RBracket => "]",
            TokenKind::LBrace => "{",
            TokenKind::RBrace => "}",
            TokenKind::If => "if",
            TokenKind::Then => "then",
            TokenKind::Else => "else",
            TokenKind::ElseIf => "elseif",
            TokenKind::Tagcase => "tagcase",
            TokenKind::Tag => "tag",
            TokenKind::While => "while",
            TokenKind::For => "for",
            TokenKind::In => "in",
            TokenKind::Do => "do",
            TokenKind::Break => "break",
            TokenKind::Continue => "continue",
            TokenKind::Begin => "begin",
            TokenKind::Comma => ",",
            TokenKind::Semicolon => ";",
            TokenKind::Colon => ":",
            TokenKind::Dot => ".",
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
            TokenKind::Concat => "||",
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
#[logos(skip r"[ \t\n\x0B\f\r]+", error = LexicalError)]
/// A single token within a CLU program. The keywords are defined by the CLU specification
/// other punctuation, literals, and identifiers are defined there as well.  CLU is not
/// case-sensitive, so the regexes for the keywords specify their case insensitivity and the
/// identifiers are transformed into lower case.
pub enum Token {
    // Comments
    #[token("%", skip_comment)]
    Comment,

    // Keywords
    #[regex("(?i-u)end")]
    End,

    // Types
    #[regex("(?i-u)type")]
    Type,
    #[regex("(?i-u)int")]
    Int,
    #[regex("(?i-u)real")]
    Real,
    #[regex("(?i-u)bool")]
    Bool,
    #[regex("(?i-u)null")]
    Null,
    #[regex("(?i-u)char")]
    Char,
    #[regex("(?i-u)string")]
    String,
    #[regex("(?i-u)any")]
    Any,
    #[regex("(?i-u)array")]
    Array,
    #[regex("(?i-u)sequence")]
    Sequence,
    #[regex("(?i-u)record")]
    Record,
    #[regex("(?i-u)oneof")]
    Oneof,
    #[regex("(?i-u)variant")]
    Variant,
    #[regex("(?i-u)struct")]
    Struct,

    #[regex("(?i-u)proc")]
    Proc,
    #[regex("(?i-u)proctype")]
    Proctype,
    #[regex("(?i-u)itertype")]
    Itertype,
    #[regex("(?i-u)iter")]
    Iter,
    #[regex("(?i-u)return")]
    Return,
    #[regex("(?i-u)returns")]
    Returns,
    #[regex("(?i-u)yield")]
    Yield,
    #[regex("(?i-u)yields")]
    Yields,
    #[regex("(?i-u)signal")]
    Signal,
    #[regex("(?i-u)signals")]
    Signals,
    #[regex("(?i-u)except")]
    Except,
    #[regex("(?i-u)when")]
    When,
    #[regex("(?i-u)where")]
    Where,
    #[regex("(?i-u)has")]
    Has,
    #[regex("(?i-u)others")]
    Others,
    #[regex("(?i-u)resignal")]
    Resignal,
    #[regex("(?i-u)exit")]
    Exit,
    #[regex("(?i-u)own")]
    Own,

    // Clusters
    #[regex("(?i-u)cluster")]
    Cluster,
    #[regex("(?i-u)is")]
    Is,
    #[regex("(?i-u)rep")]
    Rep,
    #[regex("(?i-u)cvt")]
    Cvt,
    #[regex("(?i-u)up")]
    Up,
    #[regex("(?i-u)down")]
    Down,
    #[regex("(?i-u)force")]
    Force,

    // Symbols
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,

    // Conditionals
    #[regex("(?i-u)if")]
    If,
    #[regex("(?i-u)then")]
    Then,
    #[regex("(?i-u)else")]
    Else,
    #[regex("(?i-u)elseif")]
    ElseIf,
    #[regex("(?i-u)tagcase")]
    Tagcase,
    #[regex("(?i-u)tag")]
    Tag,

    // Loops
    #[regex("(?i-u)while")]
    While,
    #[regex("(?i-u)for")]
    For,
    #[regex("(?i-u)in")]
    In,
    #[regex("(?i-u)do")]
    Do,
    #[regex("(?i-u)break")]
    Break,
    #[regex("(?i-u)continue")]
    Continue,

    // Blocks
    #[regex("(?i-u)begin")]
    Begin,

    #[token(",")]
    Comma,

    #[token(";")]
    Semicolon,
    #[token(":")]
    Colon,
    #[token(".")]
    Dot,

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
    #[regex("(?i-u)cand")]
    Cand,
    #[token("|")]
    Or,
    #[token("||")]
    Concat,
    #[regex("(?i-u)cor")]
    Cor,

    // Identifiers
    // Leave e/E followed by a digit to the real literal rule, even in 1e3foo.
    #[regex(
        r"\d+(?:[a-df-zA-DF-Z_]\w*|[eE](?:[\w&&[^0-9]]\w*)?)",
        |lex| Err(LexicalError::InvalidIdentifier(lex.slice().to_owned()))
    )]
    BadIdentifier(String),

    #[regex(r"[a-zA-Z_][a-zA-Z0-9_]*", |lex| lex.slice().to_string().to_ascii_lowercase())]
    Identifier(String),

    // Numbers
    #[regex(r"\d+", |lex| lex.slice().parse::<i64>().map_err(|_| LexicalError::InvalidToken))]
    IntegerLiteral(i64),
    #[regex(
        r"[0-9]+\.[0-9]*(?:[eE][-+]?[0-9]+)?|\.[0-9]+(?:[eE][-+]?[0-9]+)?|[0-9]+[eE][-+]?[0-9]+",
        extract_real
    )]
    RealLiteral(CluReal),

    // Boolean literals
    #[regex("(?i-u)true")]
    True,
    #[regex("(?i-u)false")]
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
    // A CLU char is one byte, so an octal escape can go up to `\377`. A string
    // literal holds bytes, not UTF-8 text: `"\303\251"` holds two chars.
    #[regex(r#"'([ -&(-\[\]-~]|\\['"\\nNtTpPbBrRvV]|\\[0-7]{3})'"#, extract_char)]
    CharLiteral(CluChar),
    #[regex(r#""([ !#-\[\]-~]|\\['"\\nNtTpPbBrRvV]|\\[0-7]{3})*""#, extract_string)]
    StringLiteral(CluString),

    #[regex("(?i-u)nil")]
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
            Token::CharLiteral(c) => write!(f, "{c}"),
            Token::StringLiteral(s) => write!(f, "{s}"),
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
            Token::Any => TokenKind::Any,
            Token::Array => TokenKind::Array,
            Token::Sequence => TokenKind::Sequence,
            Token::Record => TokenKind::Record,
            Token::Oneof => TokenKind::Oneof,
            Token::Variant => TokenKind::Variant,
            Token::Struct => TokenKind::Struct,
            Token::Proc => TokenKind::Proc,
            Token::Type => TokenKind::Type,
            Token::Proctype => TokenKind::Proctype,
            Token::Itertype => TokenKind::Itertype,
            Token::Iter => TokenKind::Iter,
            Token::Return => TokenKind::Return,
            Token::Returns => TokenKind::Returns,
            Token::Yield => TokenKind::Yield,
            Token::Yields => TokenKind::Yields,
            Token::Signal => TokenKind::Signal,
            Token::Signals => TokenKind::Signals,
            Token::Except => TokenKind::Except,
            Token::When => TokenKind::When,
            Token::Where => TokenKind::Where,
            Token::Has => TokenKind::Has,
            Token::Others => TokenKind::Others,
            Token::Resignal => TokenKind::Resignal,
            Token::Exit => TokenKind::Exit,
            Token::Own => TokenKind::Own,
            Token::Cluster => TokenKind::Cluster,
            Token::Is => TokenKind::Is,
            Token::Rep => TokenKind::Rep,
            Token::Cvt => TokenKind::Cvt,
            Token::Up => TokenKind::Up,
            Token::Down => TokenKind::Down,
            Token::Force => TokenKind::Force,
            Token::LParen => TokenKind::LParen,
            Token::RParen => TokenKind::RParen,
            Token::LBracket => TokenKind::LBracket,
            Token::RBracket => TokenKind::RBracket,
            Token::LBrace => TokenKind::LBrace,
            Token::RBrace => TokenKind::RBrace,
            Token::If => TokenKind::If,
            Token::Then => TokenKind::Then,
            Token::Else => TokenKind::Else,
            Token::ElseIf => TokenKind::ElseIf,
            Token::Tagcase => TokenKind::Tagcase,
            Token::Tag => TokenKind::Tag,
            Token::While => TokenKind::While,
            Token::For => TokenKind::For,
            Token::In => TokenKind::In,
            Token::Do => TokenKind::Do,
            Token::Break => TokenKind::Break,
            Token::Continue => TokenKind::Continue,
            Token::Begin => TokenKind::Begin,
            Token::Comma => TokenKind::Comma,
            Token::Semicolon => TokenKind::Semicolon,
            Token::Colon => TokenKind::Colon,
            Token::Dot => TokenKind::Dot,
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
            Token::Concat => TokenKind::Concat,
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
            Token::Plus | Token::Minus | Token::Concat => Some(Precedence::Additive),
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

fn skip_comment(lex: &mut logos::Lexer<Token>) -> Result<logos::Skip, LexicalError> {
    // Only LF and CRLF end a comment. A bare CR must not expose commented-out code.
    let body_start = lex.span().end;
    let rest = lex.remainder();
    let body = match rest.split_once('\n') {
        Some((line, _)) => line.strip_suffix('\r').unwrap_or(line),
        None => rest,
    };
    lex.bump(body.len());
    if let Some((offset, ch)) = body
        .char_indices()
        .find(|(_, ch)| !matches!(ch, ' '..='~' | '\t'))
    {
        let start = body_start + offset;
        let span = SourceSpan::from_byte_range(lex.source(), start..start + ch.len_utf8());
        return Err(LexicalError::InvalidCommentCharacter.at(span));
    }
    Ok(logos::Skip)
}

/// Parse a real literal while preserving whether its significand had any nonzero digit.
fn extract_real(lex: &mut logos::Lexer<Token>) -> Result<CluReal, LexicalError> {
    let slice = lex.slice();
    let start = lex.span().start;
    if slice.starts_with('.')
        && matches!(
            lex.source().as_bytes()[..start].last(),
            Some(b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_')
        )
    {
        let span = SourceSpan::from_byte_range(lex.source(), start..start + 1);
        return Err(LexicalError::MissingSeparatorBeforeReal.at(span));
    }

    // In 1..5 the first dot belongs to the real 1., so check from this side.
    if matches!(
        lex.remainder().as_bytes(),
        [b'a'..=b'z' | b'A'..=b'Z' | b'_', ..]
    ) || (slice.ends_with('.') && matches!(lex.remainder().as_bytes(), [b'.', b'0'..=b'9', ..]))
    {
        let start = lex.span().end;
        let span = SourceSpan::from_byte_range(lex.source(), start..start + 1);
        return Err(LexicalError::MissingRealSeparator.at(span));
    }
    let value = slice
        .parse::<f64>()
        .map_err(|_| LexicalError::InvalidToken)?;
    let significand = slice.split(['e', 'E']).next().unwrap_or("");
    let nonzero_significand = significand.bytes().any(|b| matches!(b, b'1'..=b'9'));
    Ok(CluReal {
        value,
        nonzero_significand,
    })
}

/// Extract a character literal from the lexer, handling escape sequences.
fn extract_char(lex: &mut logos::Lexer<Token>) -> Result<CluChar, LexicalError> {
    // The token's regex allows exactly one plain char or escape between the quotes.
    match decode_literal(lex.slice())?.as_slice() {
        [byte] => Ok(CluChar(*byte)),
        _ => Err(LexicalError::InvalidToken),
    }
}

/// Extract a string literal from the lexer, handling escape sequences.
fn extract_string(lex: &mut logos::Lexer<Token>) -> Result<CluString, LexicalError> {
    decode_literal(lex.slice()).map(CluString::from)
}

/// Decode the bytes between the delimiters of a char or string literal, replacing each escape
/// with the byte it stands for. The token regexes only admit ASCII, so each source byte is either
/// a plain char or part of an escape.
fn decode_literal(literal: &str) -> Result<Vec<u8>, LexicalError> {
    let body = &literal.as_bytes()[1..literal.len() - 1];
    let mut bytes = Vec::with_capacity(body.len());
    let mut rest = body.iter();
    while let Some(&byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let decoded = match rest.next().ok_or(LexicalError::InvalidToken)? {
            b'\'' => b'\'',
            b'"' => b'"',
            b'\\' => b'\\',
            b'n' | b'N' => b'\n',
            b't' | b'T' => b'\t',
            b'p' | b'P' => b'\x0C',
            b'b' | b'B' => b'\x08',
            b'r' | b'R' => b'\r',
            b'v' | b'V' => b'\x0B',
            &first @ b'0'..=b'7' => {
                let (Some(&second), Some(&third)) = (rest.next(), rest.next()) else {
                    return Err(LexicalError::InvalidToken);
                };
                let value = [first, second, third]
                    .into_iter()
                    .try_fold(0u16, |value, digit| match digit {
                        b'0'..=b'7' => Ok(value * 8 + u16::from(digit - b'0')),
                        _ => Err(LexicalError::InvalidToken),
                    })?;
                // `\400` to `\777` don't fit in a byte, so they are rejected here.
                u8::try_from(value).map_err(|_| LexicalError::InvalidToken)?
            }
            _ => return Err(LexicalError::InvalidToken),
        };
        bytes.push(decoded);
    }
    Ok(bytes)
}
