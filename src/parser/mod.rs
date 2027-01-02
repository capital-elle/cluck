//! Parse CLU token streams into an abstract syntax tree and report syntax errors.

pub mod ast;
mod body;
mod equate;
mod expression;
mod module;
mod recovery;
mod statement;
mod typespec;

use std::fmt;

use crate::lex::token_stream::TokenError;
use crate::lex::{SourceSpan, Token, TokenStream, token::TokenKind};
pub use equate::parse_equate_file;
pub use module::parse_module;

pub const MAX_ERRORS_PER_FILE: usize = 20;

struct Parser<'a> {
    ts: &'a mut TokenStream,
    errors: Vec<ParseError>,
    furthest_error_pos: Option<usize>,
    open_definitions: Vec<String>,
    branches: Vec<TokenKind>,
}

impl<'a> Parser<'a> {
    fn new(ts: &'a mut TokenStream) -> Self {
        Self {
            ts,
            errors: Vec::new(),
            furthest_error_pos: None,
            open_definitions: Vec::new(),
            branches: Vec::new(),
        }
    }

    fn at_limit(&self) -> bool {
        self.errors.len() == MAX_ERRORS_PER_FILE
    }

    fn record(&mut self, error: ParseError) {
        if self.at_limit() {
            return;
        }
        // A speculative parse can rewind the cursor before returning its error.
        // Use byte offsets for spanned input and token indices otherwise.
        let pos = match &error {
            ParseError::Located { span, .. } => span.start.offset,
            _ => self
                .ts
                .current_span()
                .map_or(self.ts.attempted_position(), |span| span.start.offset),
        };
        if self.furthest_error_pos.is_none_or(|prev| pos > prev) {
            self.errors.push(error);
            self.furthest_error_pos = Some(pos);
        }
    }

    /// Run `parse` while the routine or cluster called `name` is open.
    fn within<T>(&mut self, name: &str, parse: impl FnOnce(&mut Self) -> T) -> T {
        self.open_definitions.push(name.to_owned());
        let result = parse(self);
        self.open_definitions.pop();
        result
    }

    /// Return whether the next tokens close a routine or cluster, rather than a block.
    fn at_definition_end(&self) -> bool {
        let tokens = self.ts.peek_n(6);
        let Some(name) = definition_end_name(tokens) else {
            return false;
        };
        if self.open_definitions.iter().any(|open| open == name) {
            return true;
        }
        // A misspelled name still closes the routine if the routine can't continue after it.
        // `end helper end p` inside `p` is a block's end and a broken statement, so only the
        // end of an enclosing cluster counts here.
        let rest = without_semicolon(&tokens[2..]);
        rest.is_empty() || starts_definition(rest) || self.closes_enclosing_definition(rest)
    }

    fn closes_enclosing_definition(&self, tokens: &[Token]) -> bool {
        let [enclosing @ .., routine] = self.open_definitions.as_slice() else {
            return false;
        };
        // A routine can share its cluster's name. The first close then belongs to the routine.
        enclosing
            .iter()
            .any(|name| name != routine && closes_definition(tokens, name))
    }

    /// Consume a bare `end` or report the open block and leave the boundary for its owner.
    fn finish_block(
        &mut self,
        keyword: TokenKind,
        opened: Option<SourceSpan>,
    ) -> Result<(), ParseError> {
        if self.at_limit() {
            return Ok(());
        }
        if self.at_definition_end() || (self.at_body_end() && !self.ts.is_next(&Token::End)) {
            let error = ParseError::MissingEnd {
                block: keyword,
                line: opened.map(|span| span.start.line),
            };
            self.record(error.at(self.ts.current_span()));
        } else {
            self.ts.expect_next(&Token::End)?;
        }
        Ok(())
    }

    /// Report and skip an `end` that has no open block, if the routine continues after it.
    /// Otherwise the `end` is the routine's own, and its name is missing or wrong.
    fn skip_unmatched_end(&mut self) -> bool {
        let [Token::End, rest @ ..] = self.ts.peek_n(5) else {
            return false;
        };
        let rest = without_semicolon(rest);
        let continues = match rest {
            // `end t = int` is more likely a close without its name, before a module equate.
            [Token::Identifier(_), Token::Equals, ..] => false,
            [Token::Identifier(_), next, ..] => continues_statement(next),
            [Token::End, ..] => !self.closes_enclosing_definition(rest),
            [token, ..] => starts_statement(token),
            [] => false,
        };
        if continues {
            self.record(ParseError::UnmatchedEnd.at(self.ts.current_span()));
            self.ts.advance();
            self.ts.skip_semi();
        }
        continues
    }

    fn finish<T>(self, value: T) -> Result<T, Vec<ParseError>> {
        if self.errors.is_empty() {
            Ok(value)
        } else {
            Err(self.errors)
        }
    }
}

/// Return the name in `end NAME`, unless the name starts a statement after a block's bare `end`.
/// No statement is an identifier alone, so the token after the name tells the two apart.
fn definition_end_name(tokens: &[Token]) -> Option<&str> {
    match tokens {
        [Token::End, Token::Identifier(_), next, ..]
            if *next == Token::Equals || continues_statement(next) =>
        {
            None
        }
        [Token::End, Token::Identifier(name), ..] => Some(name),
        _ => None,
    }
}

fn without_semicolon(tokens: &[Token]) -> &[Token] {
    tokens.strip_prefix(&[Token::Semicolon]).unwrap_or(tokens)
}

/// Return whether `token` can follow the identifier that starts a statement.
fn continues_statement(token: &Token) -> bool {
    matches!(
        token,
        Token::Colon
            | Token::Comma
            | Token::Assign
            | Token::LParen
            | Token::LBracket
            | Token::Dot
            | Token::Dollar
    )
}

/// Return whether `token` starts a statement, leaving out identifiers, which need more lookahead.
fn starts_statement(token: &Token) -> bool {
    typespec::is_type_keyword(token)
        || statement_keyword(token)
        || matches!(token, Token::Up | Token::Down | Token::Force)
}

fn statement_keyword(token: &Token) -> bool {
    matches!(
        token,
        Token::If
            | Token::While
            | Token::For
            | Token::Tagcase
            | Token::Begin
            | Token::Return
            | Token::Yield
            | Token::Signal
            | Token::Exit
            | Token::Break
            | Token::Continue
    )
}

fn closes_definition(tokens: &[Token], name: &str) -> bool {
    definition_end_name(tokens) == Some(name)
}

fn starts_definition(tokens: &[Token]) -> bool {
    matches!(
        tokens,
        [
            Token::Identifier(_),
            Token::Equals,
            Token::Proc | Token::Iter | Token::Cluster,
            ..
        ]
    )
}

fn definition_header(ts: &TokenStream) -> bool {
    starts_definition(ts.peek_n(3))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxExpectation {
    ColonOrAssign,
    CommaOrColon,
    CommaOrRightBrace,
    CommaOrRightBracket,
    CommaOrRightParen,
    Constant,
    Equate,
    Expression,
    HasOrIn,
    TypeSet,
    OperationNameOrConstructor,
    ProcIterOrCluster,
    ProcOrIter,
}

impl fmt::Display for SyntaxExpectation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SyntaxExpectation::ColonOrAssign => "':' or ':='",
            SyntaxExpectation::CommaOrColon => "comma or colon",
            SyntaxExpectation::CommaOrRightBrace => "comma or right brace",
            SyntaxExpectation::CommaOrRightBracket => "comma or right bracket",
            SyntaxExpectation::CommaOrRightParen => "comma or right paren",
            SyntaxExpectation::Constant => "constant",
            SyntaxExpectation::Equate => "equate",
            SyntaxExpectation::Expression => "expression",
            SyntaxExpectation::HasOrIn => "has or in",
            SyntaxExpectation::TypeSet => "type set name or left brace",
            SyntaxExpectation::OperationNameOrConstructor => {
                "operation name, left bracket or left brace"
            }
            SyntaxExpectation::ProcIterOrCluster => "proc, iter or cluster",
            SyntaxExpectation::ProcOrIter => "proc or iter",
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    Located {
        error: Box<ParseError>,
        span: SourceSpan,
    },
    UnexpectedEOF,
    /// A single unexpected token kind.
    UnexpectedToken {
        got: crate::lex::Token,
        want: TokenKind,
    },
    /// A grammar position that accepts more than one token kind.
    UnexpectedSyntax {
        got: crate::lex::Token,
        want: SyntaxExpectation,
    },
    ExpectedTypeSpecifier {
        got: crate::lex::Token,
    },
    /// General parse failure.  This is a catch all for when we can't be more specific.
    ParseFailed(String),
    /// A block was still open at an enclosing branch or definition boundary.
    MissingEnd {
        block: TokenKind,
        line: Option<usize>,
    },
    /// An `end` inside a routine, with no block open for it to close.
    UnmatchedEnd,
    /// The name after `end` didn't match the name the block was opened with.
    EndNameMismatch {
        expected: String,
        got: String,
    },
    TypeSetNameMismatch {
        expected: String,
        got: String,
    },
    /// An equate file holds only equates, but this is a module header, such as a procedure's.
    ModuleInEquateFile(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Located { error, span } => write!(f, "{error} at {span}"),
            ParseError::UnexpectedEOF => write!(f, "unexpected end of file"),
            ParseError::UnexpectedToken { got, want } => {
                write!(f, "unexpected token {got}, expected {want}")
            }
            ParseError::UnexpectedSyntax { got, want } => {
                write!(f, "unexpected token {got}, expected {want}")
            }
            ParseError::ExpectedTypeSpecifier { got } => {
                write!(f, "unexpected token {got}, expected type specifier")
            }
            ParseError::ParseFailed(msg) => write!(f, "parse failed: {msg}"),
            ParseError::MissingEnd { block, line } => {
                write!(f, "missing 'end' for '{block}'")?;
                line.map_or(Ok(()), |line| write!(f, " on line {line}"))
            }
            ParseError::UnmatchedEnd => write!(f, "unmatched 'end': no block is open"),
            ParseError::EndNameMismatch { expected, got } => write!(
                f,
                "mismatched name at 'end': expected '{expected}', got '{got}'"
            ),
            ParseError::TypeSetNameMismatch { expected, got } => write!(
                f,
                "mismatched name in type set: expected '{expected}', got '{got}'"
            ),
            ParseError::ModuleInEquateFile(name) => {
                write!(f, "module '{name}' cannot be defined in an equate file")
            }
        }
    }
}

impl std::error::Error for ParseError {}

impl ParseError {
    /// Attach a source span to this error, unless it already has one.
    pub fn at(self, span: Option<SourceSpan>) -> Self {
        if matches!(self, ParseError::Located { .. }) {
            return self;
        }
        match span {
            Some(span) => ParseError::Located {
                error: Box::new(self),
                span,
            },
            None => self,
        }
    }
}

impl From<TokenError> for ParseError {
    fn from(e: TokenError) -> Self {
        match e {
            TokenError::UnexpectedEOF { span } => ParseError::UnexpectedEOF.at(span),
            TokenError::UnexpectedToken { got, want, span } => {
                ParseError::UnexpectedToken { got, want }.at(span)
            }
        }
    }
}

/// Closing delimiter for comma-separated lists, pairing its token with its expected-syntax error.
#[derive(Clone, Copy)]
enum ListDelimiter {
    Paren,
    Bracket,
    Brace,
}

impl ListDelimiter {
    fn closing_token(self) -> &'static Token {
        match self {
            ListDelimiter::Paren => &Token::RParen,
            ListDelimiter::Bracket => &Token::RBracket,
            ListDelimiter::Brace => &Token::RBrace,
        }
    }

    fn separator_or_closing(self) -> SyntaxExpectation {
        match self {
            ListDelimiter::Paren => SyntaxExpectation::CommaOrRightParen,
            ListDelimiter::Bracket => SyntaxExpectation::CommaOrRightBracket,
            ListDelimiter::Brace => SyntaxExpectation::CommaOrRightBrace,
        }
    }
}

fn unexpected_syntax(ts: &TokenStream, want: SyntaxExpectation) -> ParseError {
    let span = ts.current_span();
    match ts.peek() {
        Some(got) => ParseError::UnexpectedSyntax {
            got: got.clone(),
            want,
        }
        .at(span),
        None => ParseError::UnexpectedEOF.at(span),
    }
}

/// Return the smallest span covering all present spans.
fn cover(spans: impl IntoIterator<Item = Option<SourceSpan>>) -> Option<SourceSpan> {
    spans.into_iter().flatten().reduce(SourceSpan::cover)
}

/// Parse the rest of a comma-separated list (`item, ... closing`) after `first` has been read,
/// consuming `closing`. After a trailing comma, `parse_item` supplies the error.
fn finish_comma_list<T>(
    ts: &mut TokenStream,
    first: T,
    delimiter: ListDelimiter,
    mut parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    let mut items = vec![first];
    while !ts.eat_if(delimiter.closing_token()) {
        if !ts.eat_if(&Token::Comma) {
            return Err(unexpected_syntax(ts, delimiter.separator_or_closing()));
        }
        items.push(parse_item(ts)?);
    }
    Ok(items)
}

/// Parse a non-empty comma-separated list (`item, ... closing`), consuming `closing`.
/// After a trailing comma, `parse_item` supplies the error.
fn parse_comma_list<T>(
    ts: &mut TokenStream,
    delimiter: ListDelimiter,
    mut parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    let first = parse_item(ts)?;
    finish_comma_list(ts, first, delimiter, parse_item)
}

/// Parse an optionally empty comma-separated list (`[ item, ... ] closing`), consuming `closing`.
/// After a trailing comma, `parse_item` supplies the error.
fn parse_optional_comma_list<T>(
    ts: &mut TokenStream,
    delimiter: ListDelimiter,
    parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    if ts.eat_if(delimiter.closing_token()) {
        return Ok(vec![]);
    }
    parse_comma_list(ts, delimiter, parse_item)
}

/// Parse `( item, item, ... )` with at least one item, such as a `returns` type list or the
/// values of a `return` statement.
fn parse_parenthesized_list<T>(
    ts: &mut TokenStream,
    parse_item: impl FnMut(&mut TokenStream) -> Result<T, ParseError>,
) -> Result<Vec<T>, ParseError> {
    ts.expect_next(&Token::LParen)?;
    parse_comma_list(ts, ListDelimiter::Paren, parse_item)
}

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::lex::Token;
    use crate::parser::ast;
    use crate::testing::utils::{
        diagnostic, for_each_fixture, for_each_fixture_with_extension, parse_str, spanned_stream,
        try_parse_equate_file_str, try_parse_located_equate_file_str, try_parse_located_str,
        try_parse_str,
    };

    use serde::Serialize;

    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub err: String,
    }

    #[derive(Debug, Serialize)]
    struct TestGoodData {
        pub src: String,
        pub res: String,
    }

    #[test]
    fn parse_errors_leave_the_rejected_token_in_place() {
        for (source, rejected) in [
            ("(x int)", Token::Int),
            ("(x: array[])", Token::RBracket),
            ("() end 42", Token::IntegerLiteral(42)),
            ("() end q;", Token::Identifier("q".into())),
        ] {
            let mut stream = spanned_stream(source);
            assert!(
                super::module::parse_proc(&mut super::Parser::new(&mut stream), "p".into())
                    .is_err(),
                "{source}"
            );
            assert_eq!(stream.peek(), Some(&rejected), "{source}");
        }
    }

    #[test]
    fn speculative_types_leave_existing_diagnostics_untouched() {
        let src = ") a + 1 array[int]$new() point${x: 1,} ; )";
        for mut stream in [
            spanned_stream(src),
            super::TokenStream::new(crate::lex::token::lex_src_or_die(src)),
        ] {
            let mut parser = super::Parser::new(&mut stream);
            let first = super::expression::parse_expression(parser.ts).unwrap_err();
            parser.record(first);
            parser.ts.advance();
            let saved = (parser.errors.clone(), parser.furthest_error_pos);

            // Both type trials decline. Only the token stream is borrowed by a trial.
            super::expression::parse_expression(parser.ts).unwrap();
            super::expression::parse_constant(parser.ts).unwrap();
            let start = parser.ts.position();
            let failed = super::expression::parse_expression(parser.ts).unwrap_err();
            assert_eq!(parser.ts.position(), start);
            assert_eq!((parser.errors.clone(), parser.furthest_error_pos), saved);
            parser.record(failed);
            parser.resume(start, super::recovery::Resume::Statement);
            assert_eq!(parser.ts.peek(), Some(&Token::RParen));
            let last = super::expression::parse_expression(parser.ts).unwrap_err();
            parser.record(last);
            assert_eq!(parser.errors.len(), 3);
        }
    }

    #[test]
    fn nested_statements_stop_at_the_error_limit() {
        for (last, rejected) in [("x := )", Token::RParen), ("tagcase u end;", Token::End)] {
            let source = format!(
                "p = proc () if a then {} {last} else return end end p",
                "x := ) ".repeat(super::MAX_ERRORS_PER_FILE - 1)
            );
            let mut ts = spanned_stream(&source);
            let errors = super::parse_module(&mut ts).unwrap_err();
            assert_eq!(errors.len(), super::MAX_ERRORS_PER_FILE);
            assert!(ts.is_next(&rejected), "{last}");
        }
    }

    #[test]
    fn invalid_initializer_returns_parse_error() {
        assert!(try_parse_str("start_up = proc()\n  value: int := )\nend start_up").is_err());
    }

    #[test]
    fn parenthesized_equate_span_includes_closing_paren() {
        let ast = try_parse_located_str("start_up = proc()\n  limit = (10);\nend start_up\n")
            .expect("source should parse");
        let ast::TopLevelItem::Procedure(proc) = &ast.components[0].node else {
            panic!("expected a procedure");
        };
        let span = proc.body.equates[0].span.expect("equate span");
        assert_eq!(span.to_string(), "line 2, columns 3-15");
    }

    fn diagnostics(errors: Vec<super::ParseError>) -> String {
        errors.into_iter().map(diagnostic).collect()
    }

    #[test]
    fn recovery() {
        for_each_fixture(file!(), "test_inputs/recovery", |path| {
            let src = std::fs::read_to_string(path).unwrap();
            let err = diagnostics(try_parse_located_str(&src).unwrap_err());
            assert_pretty_snapshot!(TestData { src, err });
        });
        for_each_fixture_with_extension(file!(), "test_inputs/recovery", "equ", |path| {
            let src = std::fs::read_to_string(path).unwrap();
            let errors = try_parse_located_equate_file_str(&src).unwrap_err();
            let unspanned = try_parse_equate_file_str(&src).unwrap_err();
            let bare: Vec<_> = errors
                .iter()
                .map(|error| match error {
                    super::ParseError::Located { error, .. } => error.as_ref(),
                    other => other,
                })
                .collect();
            assert!(bare.into_iter().eq(&unspanned), "{unspanned:?}");
            let err = diagnostics(errors);
            assert_pretty_snapshot!(TestData { src, err });
        });
    }

    #[test]
    fn every_good_input_prefix_finishes_with_bounded_errors() {
        for (dir, ext) in [
            ("test_inputs/good_inputs", "clu"),
            ("test_inputs/equate_files/good", "equ"),
        ] {
            for_each_fixture_with_extension(file!(), dir, ext, |path| {
                let src = std::fs::read_to_string(path).unwrap();
                let tokens = crate::lex::token::lex_src_or_die(&src);
                for len in 0..=tokens.len() {
                    let mut ts = super::TokenStream::new(tokens[..len].to_vec());
                    let errors = if ext == "equ" {
                        super::parse_equate_file(&mut ts).err()
                    } else {
                        super::parse_module(&mut ts).err()
                    };
                    if let Some(errors) = errors {
                        assert!(
                            (1..=20).contains(&errors.len()),
                            "{} prefix {len}",
                            path.display()
                        );
                    }
                }
            });
        }
    }

    #[test]
    fn errors_within_one_routine_stop_at_the_limit() {
        let source = format!("p = proc () {} return end p", "end ".repeat(25));
        let mut ts = spanned_stream(&source);
        let errors = super::parse_module(&mut ts).unwrap_err();
        assert_eq!(errors.len(), super::MAX_ERRORS_PER_FILE);
        assert!(ts.is_next(&Token::End), "parsing continued past the limit");
    }

    #[test]
    fn test_bad_parses() {
        for_each_fixture(file!(), "test_inputs/bad_inputs", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let r = TestData {
                src: src_txt.to_owned(),
                err: diagnostics(
                    try_parse_located_str(&src_txt).expect_err("fixture should fail to parse"),
                ),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_good_parses() {
        for_each_fixture(file!(), "test_inputs/good_inputs", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let module = parse_str(&src_txt);
            let r = TestGoodData {
                src: src_txt.to_owned(),
                res: format!("{module:#?}"),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_good_equate_files() {
        for_each_fixture_with_extension(file!(), "test_inputs/equate_files/good", "equ", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let equates = try_parse_equate_file_str(&src_txt).expect("equate file should parse");
            let r = TestGoodData {
                src: src_txt.to_owned(),
                res: format!("{equates:#?}"),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_bad_equate_files() {
        for_each_fixture_with_extension(file!(), "test_inputs/equate_files/bad", "equ", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let r = TestData {
                src: src_txt.to_owned(),
                err: diagnostics(
                    try_parse_located_equate_file_str(&src_txt)
                        .expect_err("fixture should fail to parse"),
                ),
            };
            assert_pretty_snapshot!(r);
        })
    }
}
