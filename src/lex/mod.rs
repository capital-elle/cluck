//! Lex CLU source into tokens and expose source spans, token streams, and lexical errors.

mod literal;
mod span;
pub mod token;
pub mod token_stream;

use std::fmt;

// Re-export the lexer's public types.
pub use literal::{CluChar, CluReal, CluString};
pub use span::{SourcePosition, SourceSpan};
pub use token::Token;
pub use token_stream::{SpannedToken, TokenStream};

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum LexicalError {
    Located {
        error: Box<LexicalError>,
        span: SourceSpan,
    },
    InvalidIdentifier(String),
    MissingRealSeparator,
    MissingSeparatorBeforeReal,
    InvalidCommentCharacter,
    IntegerLiteralOutOfRange,
    #[default]
    InvalidToken,
}

impl fmt::Display for LexicalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LexicalError::Located { error, span } => write!(f, "{error} at {span}"),
            LexicalError::InvalidIdentifier(s) => {
                write!(
                    f,
                    "invalid identifier '{s}' (identifiers cannot start with a digit)"
                )
            }
            LexicalError::MissingRealSeparator => {
                write!(f, "missing separator after real literal")
            }
            LexicalError::MissingSeparatorBeforeReal => {
                write!(f, "missing separator before real literal")
            }
            LexicalError::InvalidCommentCharacter => {
                write!(
                    f,
                    "comments may contain only printing ASCII characters and horizontal tabs"
                )
            }
            LexicalError::IntegerLiteralOutOfRange => write!(f, "integer literal out of range"),
            LexicalError::InvalidToken => write!(f, "invalid token"),
        }
    }
}

impl std::error::Error for LexicalError {}

impl LexicalError {
    /// Attach a source span to this error, unless it already has one.
    pub fn at(self, span: SourceSpan) -> Self {
        if matches!(self, LexicalError::Located { .. }) {
            return self;
        }
        LexicalError::Located {
            error: Box::new(self),
            span,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::assert_pretty_snapshot;
    use crate::lex::token::{Token, lex_src, lex_src_or_die};
    use crate::lex::{CluChar, CluReal, CluString, LexicalError, SourceSpan};
    use crate::testing::utils::for_each_fixture;

    use serde::Serialize;

    #[derive(Debug, Serialize)]
    struct TestData {
        pub src: String,
        pub tokens: String,
    }

    #[derive(Debug, Serialize)]
    struct ErrTestData {
        pub src: String,
        pub err: String,
    }

    #[test]
    fn located_error_keeps_its_original_span() {
        let original_span = SourceSpan::from_byte_range("bad token", 0..3);
        let outer_span = SourceSpan::from_byte_range("bad token", 4..9);
        let error = LexicalError::InvalidToken.at(original_span).at(outer_span);

        assert_eq!(
            error,
            LexicalError::Located {
                error: Box::new(LexicalError::InvalidToken),
                span: original_span,
            }
        );
    }

    #[test]
    fn real_literal_range_includes_both_exact_endpoints() {
        // The maximum is an integer and the minimum is 2^-1022.
        let max = format!("{:.0}.", f64::MAX);
        let min = format!("{:.1022}", f64::MIN_POSITIVE);
        let below_min = &min[..min.len() - 1];
        assert_eq!(
            lex_src_or_die(&format!("{max}0 {max}1 {min} {below_min}")),
            [
                Token::RealLiteral(CluReal::Value(f64::MAX)),
                Token::RealLiteral(CluReal::Overflow),
                Token::RealLiteral(CluReal::Value(f64::MIN_POSITIVE)),
                Token::RealLiteral(CluReal::Underflow),
            ]
        );
    }

    #[test]
    fn char_literals_display_as_clu_source() {
        let shown: Vec<String> = [
            b'a', b' ', b'\'', b'"', b'\\', b'\n', 0, 0o177, 0o200, 0o377,
        ]
        .into_iter()
        .map(|c| Token::CharLiteral(CluChar(c)).to_string())
        .collect();
        assert_eq!(
            shown,
            [
                "'a'", "' '", "'\\''", "'\"'", "'\\\\'", "'\\n'", "'\\000'", "'\\177'", "'\\200'",
                "'\\377'"
            ]
        );
    }

    #[test]
    fn string_literals_display_as_clu_source() {
        let token = Token::StringLiteral(CluString::from(&b"\xc3\xa9 \"'\\\t~"[..]));
        assert_eq!(token.to_string(), r#""\303\251 \"'\\\t~""#);
    }

    // Snapshots print literals through the same escape table the lexer decodes with, so they
    // can't catch two escapes swapped in both. Check each named escape against its byte.
    #[test]
    fn named_escapes_decode_to_their_bytes() {
        let escapes = [
            ("'", b'\''),
            ("\"", b'"'),
            ("\\", b'\\'),
            ("n", b'\n'),
            ("t", b'\t'),
            ("p", 0x0C),
            ("b", 0x08),
            ("r", b'\r'),
            ("v", 0x0B),
        ];
        for (escape, byte) in escapes {
            for escape in [escape.to_owned(), escape.to_uppercase()] {
                let src = format!("'\\{escape}' \"\\{escape}\"");
                assert_eq!(
                    lex_src_or_die(&src),
                    [
                        Token::CharLiteral(CluChar(byte)),
                        Token::StringLiteral(CluString::from(vec![byte])),
                    ],
                    "escape \\{escape}"
                );
            }
        }
    }

    #[test]
    fn every_byte_literal_relexes_from_its_display() {
        for c in 0..=u8::MAX {
            for token in [
                Token::CharLiteral(CluChar(c)),
                Token::StringLiteral(CluString::from(vec![c, b'x', c])),
            ] {
                assert_eq!(lex_src_or_die(&token.to_string()), [token]);
            }
        }
    }

    #[test]
    fn malformed_literals_are_lexical_errors() {
        let malformed = [
            (r"'\q'", "unknown escape letter"),
            (r#""\q""#, "unknown escape letter"),
            (r"'\9'", "9 is not an octal digit"),
            (r#""\9""#, "9 is not an octal digit"),
            (r"'\20'", "octal escapes have three digits"),
            (r#""\20""#, "octal escapes have three digits"),
            (r"'\018'", "the third digit is not octal"),
            (r#""ok\018""#, "the third digit is not octal"),
            (r"'\400'", "octal escapes stop at \\377"),
            (r#""\400""#, "octal escapes stop at \\377"),
            ("'''", "a quote char must be escaped"),
            (r"'\'", "the backslash escapes the closing quote"),
            ("'\t'", "a tab must be escaped"),
            ("\"a\tb\"", "a tab must be escaped"),
            ("'\n'", "a newline must be escaped"),
            ("\"line one\nline two\"", "a newline must be escaped"),
            ("\"a\x01b\"", "control characters must be escaped"),
            ("'\x7f'", "DEL must be escaped"),
            ("\"a\x7fb\"", "DEL must be escaped"),
            ("'é'", "source literals are ASCII"),
            ("\"café\"", "source literals are ASCII"),
        ];
        for (literal, why) in malformed {
            assert!(
                lex_src(literal).any(|token| token.is_err()),
                "{literal:?} should not lex: {why}"
            );
        }
    }

    // Later stages compare names as plain strings, so this is the only place case is folded.
    #[test]
    fn identifiers_are_case_insensitive() {
        assert_eq!(
            lex_src_or_die("Total TOTAL total"),
            vec![Token::Identifier("total".to_owned()); 3]
        );
    }

    #[test]
    fn missing_separator_leaves_the_word_for_the_next_token() {
        for (src, word) in [
            ("1E3foo", Token::Identifier("foo".into())),
            ("1.0then", Token::Then),
        ] {
            let mut tokens = lex_src(src).spanned();
            let error =
                LexicalError::MissingRealSeparator.at(SourceSpan::from_byte_range(src, 3..4));
            assert_eq!(tokens.next(), Some((Err(error), 0..3)));
            assert_eq!(tokens.next(), Some((Ok(word), 3..src.len())));
        }
    }

    #[test]
    fn invalid_comment_consumes_the_line_but_highlights_only_the_first_error() {
        let src = "x % a\rhidden\x7f\r\ny";
        let mut tokens = lex_src(src);
        assert_eq!(tokens.next(), Some(Ok(Token::Identifier("x".into()))));
        assert_eq!(
            tokens.next(),
            Some(Err(
                LexicalError::InvalidCommentCharacter.at(SourceSpan::from_byte_range(src, 5..6))
            ))
        );
        assert_eq!(tokens.next(), Some(Ok(Token::Identifier("y".into()))));
    }

    #[test]
    fn integer_literal_must_fit_in_an_int() {
        assert_eq!(
            lex_src_or_die("9223372036854775807"),
            vec![Token::IntegerLiteral(i64::MAX)]
        );

        let src = "x := 9223372036854775808";
        let (result, range) = lex_src(src).spanned().nth(2).unwrap();
        assert_eq!(range, 5..src.len());
        assert_eq!(
            result
                .unwrap_err()
                .at(SourceSpan::from_byte_range(src, range))
                .to_string(),
            "integer literal out of range at line 1, columns 6-25"
        );

        assert_eq!(
            lex_src("\u{0663}").next(),
            Some(Err(LexicalError::InvalidToken))
        );
    }

    #[test]
    fn error_after_crlf_comment_has_the_original_byte_range() {
        let src = "\r\n% note\r\n  4foo\r\n";
        let (result, range) = lex_src(src).spanned().next().unwrap();
        assert_eq!(result, Err(LexicalError::InvalidIdentifier("4foo".into())));
        assert_eq!(range, 12..16);
        assert_eq!(
            SourceSpan::from_byte_range(src, range).to_string(),
            "line 3, columns 3-7"
        );
    }

    #[test]
    fn test_lex_files() {
        for_each_fixture(file!(), "test_inputs/good", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens = lex_src_or_die(&src_txt);
            let r = TestData {
                src: src_txt.to_owned(),
                tokens: format!("{:#?}", tokens),
            };
            assert_pretty_snapshot!(r);
        })
    }

    #[test]
    fn test_bad_lex_files() {
        for_each_fixture(file!(), "test_inputs/bad", |path| {
            let src_txt = std::fs::read_to_string(path).unwrap();
            let tokens: Vec<_> = lex_src(&src_txt).collect();
            let mut err = None;
            for t in tokens {
                if let Err(lex_err) = t {
                    err = Some(lex_err);
                    break;
                }
            }
            assert!(err.is_some());
            let r = ErrTestData {
                src: src_txt.to_owned(),
                err: format!("{:?}", err.unwrap()),
            };
            assert_pretty_snapshot!(r);
        })
    }
}
