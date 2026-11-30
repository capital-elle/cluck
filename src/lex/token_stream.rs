//! Provide a span-aware token stream with lookahead and speculative parsing.

use crate::lex::token::{Token, TokenKind};
use crate::lex::SourceSpan;
/// A TokenStream is, as its name suggests, a stream of tokens.  This will be used to work with the
/// tokens in the parser phase to generate the AST.  It provides look-ahead functionality so that
/// we can better understand how to transition in the grammar.
pub struct TokenStream {
    tokens: Vec<Token>,
    spans: Vec<Option<SourceSpan>>,
    pos: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpannedToken {
    pub token: Token,
    pub span: SourceSpan,
}

pub enum TokenError {
    UnexpectedEOF {
        span: Option<SourceSpan>,
    },
    UnexpectedToken {
        got: Token,
        want: TokenKind,
        span: Option<SourceSpan>,
    },
    UnexpectedType {
        got: Token,
        want: TokenKind,
        span: Option<SourceSpan>,
    },
}

impl TokenStream {
    /// Create a new token stream from a vector of tokens without span information.
    pub fn new(tokens: Vec<Token>) -> TokenStream {
        let spans = vec![None; tokens.len()];
        TokenStream {
            tokens,
            spans,
            pos: 0,
        }
    }

    /// Create a new token stream from a vector of spanned tokens.
    pub fn from_spanned(tokens: Vec<SpannedToken>) -> TokenStream {
        let (tokens, spans) = tokens
            .into_iter()
            .map(|token| (token.token, Some(token.span)))
            .unzip();
        TokenStream {
            tokens,
            spans,
            pos: 0,
        }
    }

    /// The next token's span, or the position immediately after the final token at EOF.
    pub fn current_span(&self) -> Option<SourceSpan> {
        self.spans
            .get(self.pos)
            .copied()
            .flatten()
            .or_else(|| self.spans.last().copied().flatten().map(eof_span))
    }

    /// The span of the most recently consumed token, if any.
    pub fn previous_span(&self) -> Option<SourceSpan> {
        self.pos
            .checked_sub(1)
            .and_then(|index| self.spans.get(index).copied().flatten())
    }

    /// Run `parse`, keeping consumed tokens only when it returns `Ok(Some(_))`.
    pub(crate) fn attempt<T, E>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<Option<T>, E>,
    ) -> Result<Option<T>, E> {
        let start = self.pos;
        let result = parse(self);
        if !matches!(result, Ok(Some(_))) {
            self.pos = start;
        }
        result
    }

    /// Return the next token in the stream, consuming it.
    pub fn advance(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    /// Return the next token without consuming it.
    pub fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    /// Return the next n tokens without consuming them.
    pub fn peek_n(&self, n: usize) -> &[Token] {
        let end = (self.pos + n).min(self.tokens.len());
        &self.tokens[self.pos..end]
    }

    /// Get the next n tokens, consuming them.
    pub fn get_next(&mut self, n: usize) -> Vec<Token> {
        let mut vec = vec![];

        for _ in 0..n {
            match self.advance() {
                Some(t) => vec.push(t.clone()),
                None => break,
            }
        }
        vec
    }

    /// Returns `true` if there are no more tokens to consume.
    pub fn is_empty(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    /// Returns the number of tokens remaining in the stream.
    pub fn len(&self) -> usize {
        self.tokens.len() - self.pos
    }

    /// Consume the next token in the stream, returning OK(Token) if it matches
    /// the expected token, and Err(Token) if it does not.
    pub fn expect_next(&mut self, want: &Token) -> Result<Token, TokenError> {
        let span = self.current_span();
        let got = self
            .advance()
            .ok_or(TokenError::UnexpectedEOF { span })?
            .clone();

        if got == *want {
            Ok(got)
        } else {
            Err(TokenError::UnexpectedToken {
                got,
                want: want.kind(),
                span,
            })
        }
    }

    /// Consume the next token in the stream if it matches the target token.
    pub fn eat_if(&mut self, want: &Token) -> bool {
        if self.peek() == Some(want) {
            self.advance();
            true
        } else {
            false
        }
    }

    /// Consume the next token in the stream, returning `Ok(Token)` if its discriminant
    /// matches the expected one, and Err(Token) if it does not.
    pub fn expect_next_type(&mut self, want: TokenKind) -> Result<Token, TokenError> {
        let span = self.current_span();
        let got = self
            .advance()
            .ok_or(TokenError::UnexpectedEOF { span })?
            .clone();
        if got.kind() == want {
            Ok(got)
        } else {
            Err(TokenError::UnexpectedType { got, want, span })
        }
    }

    /// Returns `true` if the next token matches the expected token, without consuming it.
    pub fn is_next(&self, want: &Token) -> bool {
        self.peek() == Some(want)
    }

    /// Check if the next n tokens match the expected sequence, without consuming them.
    pub fn check_tokens(&self, want: &[Token]) -> Result<(), TokenError> {
        let got = self.peek_n(want.len());
        if got.len() != want.len() {
            return Err(TokenError::UnexpectedEOF {
                span: self.current_span(),
            });
        }
        for (index, (want_tok, got_tok)) in want.iter().zip(got).enumerate() {
            if got_tok != want_tok {
                return Err(TokenError::UnexpectedToken {
                    got: got_tok.clone(),
                    want: want_tok.kind(),
                    span: self.spans.get(self.pos + index).copied().flatten(),
                });
            }
        }
        Ok(())
    }

    /// Check if the next n token kinds match the expected sequence, without consuming them.
    pub fn check_token_types(&self, want: &[TokenKind]) -> Result<(), TokenError> {
        let got = self.peek_n(want.len());
        if got.len() != want.len() {
            return Err(TokenError::UnexpectedEOF {
                span: self.current_span(),
            });
        }
        for (index, (want_kind, got_tok)) in want.iter().zip(got).enumerate() {
            if got_tok.kind() != *want_kind {
                return Err(TokenError::UnexpectedType {
                    got: got_tok.clone(),
                    want: *want_kind,
                    span: self.spans.get(self.pos + index).copied().flatten(),
                });
            }
        }
        Ok(())
    }

    /// Skip the next token if it is a semicolon, handling CLU's optional semicolons.
    pub fn skip_semi(&mut self) {
        if let Some(Token::Semicolon) = self.peek() {
            self.advance();
        }
    }
}

/// Create a zero-width span at the end of the given span, representing EOF position.
fn eof_span(span: SourceSpan) -> SourceSpan {
    SourceSpan {
        start: span.end,
        end: span.end,
    }
}

#[cfg(test)]
mod tests {
    use crate::lex::token::{Token, TokenKind};
    use crate::lex::token_stream::TokenStream;
    use insta::assert_debug_snapshot;

    #[test]
    fn test_basic_stream() {
        let tokens = vec![
            Token::Identifier("test".to_owned()),
            Token::Equals,
            Token::Proc,
            Token::LParen,
            Token::RParen,
        ];

        let mut stream = TokenStream::new(tokens);
        assert!(!stream.is_empty());

        assert_eq!(stream.peek(), Some(&Token::Identifier("test".to_owned())));
        assert_eq!(
            stream.advance(),
            Some(&Token::Identifier("test".to_owned()))
        );

        // consume the rest.
        assert_eq!(stream.advance(), Some(&Token::Equals));
        assert_eq!(stream.advance(), Some(&Token::Proc));
        assert_eq!(stream.advance(), Some(&Token::LParen));
        assert_eq!(stream.advance(), Some(&Token::RParen));

        // now things should be empty.
        assert_eq!(stream.peek(), None);
        assert_eq!(stream.peek_n(2), &[]);
        assert_eq!(stream.advance(), None);
        assert!(stream.is_empty());
    }

    #[test]
    fn test_peek_ahead() {
        let tokens = vec![
            Token::Identifier("foo".to_owned()),
            Token::Identifier("bar".to_owned()),
        ];

        let mut stream = TokenStream::new(tokens);

        assert_eq!(stream.peek_n(2).len(), 2);
        assert_debug_snapshot!(stream.peek_n(2), @r#"
        [
            Identifier(
                "foo",
            ),
            Identifier(
                "bar",
            ),
        ]
        "#);

        assert_eq!(stream.peek_n(5).len(), 2);
        assert_debug_snapshot!(stream.peek_n(5), @r#"
        [
            Identifier(
                "foo",
            ),
            Identifier(
                "bar",
            ),
        ]
        "#);

        stream.advance();
        stream.advance();

        assert!(stream.is_empty());
        assert_eq!(stream.peek_n(2).len(), 0);
        assert_debug_snapshot!(stream.peek_n(2),@"[]");
    }

    #[test]
    fn test_get_next() {
        let tokens = vec![
            Token::Identifier("foo".to_owned()),
            Token::Identifier("bar".to_owned()),
        ];

        let mut stream = TokenStream::new(tokens);

        let next = stream.get_next(2);
        assert_eq!(next.len(), 2);
        assert_debug_snapshot!(next, @r#"
        [
            Identifier(
                "foo",
            ),
            Identifier(
                "bar",
            ),
        ]
        "#);
        assert!(stream.is_empty());
    }

    #[test]
    fn test_expect_tokens() {
        let tokens = vec![
            Token::Identifier("foo".to_owned()),
            Token::Identifier("bar".to_owned()),
        ];

        let stream = TokenStream::new(tokens);

        let want = vec![
            Token::Identifier("foo".to_owned()),
            Token::Identifier("bar".to_owned()),
        ];

        assert!(stream.check_tokens(&want).is_ok());

        let want = vec![
            Token::Identifier("foo".to_owned()),
            Token::Identifier("baz".to_owned()),
        ];

        assert!(stream.check_tokens(&want).is_err());
    }

    #[test]
    fn test_expect() {
        let tokens = vec![
            Token::Identifier("foo".to_owned()),
            Token::Identifier("bar".to_owned()),
        ];

        let mut stream = TokenStream::new(tokens);

        let want = Token::Identifier("foo".to_owned());
        assert!(stream.expect_next(&want).is_ok());

        let want = Token::Identifier("baz".to_owned());
        assert!(stream.expect_next(&want).is_err());
    }
    #[test]
    fn test_expect_next_type() {
        let tokens = vec![Token::Proc, Token::Identifier("bar".to_owned())];

        let mut stream = TokenStream::new(tokens);

        let want = TokenKind::Proc;
        assert!(stream.expect_next_type(want).is_ok());

        let want = TokenKind::Proc;
        assert!(stream.expect_next_type(want).is_err());
    }

    #[test]
    fn test_next_types() {
        let tokens = vec![Token::Proc, Token::Identifier("bar".to_owned())];

        let stream = TokenStream::new(tokens);

        let want = vec![TokenKind::Proc, TokenKind::Identifier];
        assert!(stream.check_token_types(&want).is_ok());

        let want = vec![TokenKind::Proc, TokenKind::BadIdentifier];
        assert!(stream.check_token_types(&want).is_err());
    }

    #[test]
    fn test_attempt_commits_on_some_and_restores_on_none_or_err() {
        let tokens = vec![
            Token::Proc,
            Token::Identifier("bar".to_owned()),
            Token::Equals,
        ];

        let mut stream = TokenStream::new(tokens.clone());
        let ok: Result<Option<Token>, ()> = stream.attempt(|ts| {
            let first = ts.advance().cloned();
            Ok(first)
        });
        assert_eq!(ok, Ok(Some(Token::Proc)));
        assert_eq!(stream.peek(), Some(&Token::Identifier("bar".to_owned())));

        let none: Result<Option<Token>, ()> = stream.attempt(|ts| {
            ts.advance();
            Ok(None)
        });
        assert_eq!(none, Ok(None));
        assert_eq!(stream.peek(), Some(&Token::Identifier("bar".to_owned())));

        let err: Result<Option<Token>, &str> = stream.attempt(|ts| {
            ts.advance();
            Err("boom")
        });
        assert_eq!(err, Err("boom"));
        assert_eq!(stream.peek(), Some(&Token::Identifier("bar".to_owned())));

        let mut nested = TokenStream::new(tokens);
        let outer: Result<Option<()>, ()> = nested.attempt(|ts| {
            let inner: Option<Token> = ts.attempt(|ts| Ok(ts.advance().cloned()))?;
            assert_eq!(inner, Some(Token::Proc));
            assert_eq!(ts.peek(), Some(&Token::Identifier("bar".to_owned())));
            Ok(None)
        });
        assert_eq!(outer, Ok(None));
        assert_eq!(nested.peek(), Some(&Token::Proc));
    }
}
