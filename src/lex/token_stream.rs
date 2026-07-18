use std::collections::VecDeque;

use crate::lex::token::Token;
/// A TokenStream is, as its name suggests, a stream of tokens.  This will be used to work with the
/// tokens in the parser phase to generate the AST.  It provides look-ahead functionality so that
/// we can better understand how to transition in the grammar.
pub struct TokenStream {
    tokens: VecDeque<Token>,
    checkpoints: Vec<VecDeque<Token>>,
}

pub enum TokenError {
    UnexpectedEOF,
    UnexpectedToken(Token, String),
    UnexpectedType(Token, String),
}

impl TokenStream {
    pub fn new(tokens: Vec<Token>) -> TokenStream {
        TokenStream {
            tokens: tokens.into(),
            checkpoints: vec![],
        }
    }

    pub fn restore(&mut self, tokens: &[Token]) {
        // There is probably a better way to do this, but for now we'll just
        // loop and clone.
        for iu in tokens.iter().rev() {
            self.tokens.push_front(iu.clone());
        }
    }

    pub fn checkpoint(&mut self) {
        self.checkpoints.push(self.tokens.clone());
    }

    pub fn rollback(&mut self) {
        self.tokens = self.checkpoints.pop().expect("rollback without checkpoint");
    }

    pub fn commit(&mut self) {
        self.checkpoints.pop();
    }

    // Return the next token in the stream, consuming it.
    // TODO(quality-plan Phase 3.1): the cursor-based rewrite renames this to
    // `advance()`, at which point this allow goes away.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<Token> {
        self.tokens.pop_front()
    }

    /// Return the next token without consuming it.
    pub fn peek(&self) -> Option<Token> {
        let front = self.tokens.front();
        front.cloned()
    }

    /// Return the next n tokens without consuming them.
    pub fn peek_n(&self, n: usize) -> Vec<Token> {
        let mut vec = vec![];

        for i in 0..n {
            let e = self.tokens.get(i);
            match e {
                Some(t) => vec.push(t.clone()),
                None => break,
            }
        }
        vec
    }

    /// Get the next n tokens, consuming them.
    pub fn get_next(&mut self, n: usize) -> Vec<Token> {
        let mut vec = vec![];

        for _ in 0..n {
            let e = self.next();
            match e {
                Some(t) => vec.push(t),
                None => break,
            }
        }
        vec
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    /// Consume the next token in the stream, returning OK(Token) if it matches
    /// the expected token, and Err(Token) if it does not.
    pub fn expect_next(&mut self, want: &Token) -> Result<Token, TokenError> {
        let got = self.next().ok_or(TokenError::UnexpectedEOF)?;

        if got == *want {
            Ok(got)
        } else {
            Err(TokenError::UnexpectedToken(got, want.token_text()))
        }
    }

    // Consume the next token in the stream if it matches the target token.
    pub fn eat_if(&mut self, want: &Token) -> bool {
        if self.peek() == Some(want.clone()) {
            self.next();
            true
        } else {
            false
        }
    }

    /// Consume the next token in the stream, returning OK(Token) if its discrimiant
    /// matches the expected one, and Err(Token) if it does not.
    pub fn expect_next_type(&mut self, want: &str) -> Result<Token, TokenError> {
        let got = self.next().ok_or(TokenError::UnexpectedEOF)?;
        let desc = got.token_text();
        if desc == *want {
            Ok(got)
        } else {
            Err(TokenError::UnexpectedToken(got, want.to_string()))
        }
    }

    /// Check to see if the next token is the one we expect.   This is just a boolean operation
    /// and does not consume the token.
    pub fn is_next(&self, want: &Token) -> bool {
        match self.peek() {
            Some(t) => t == *want,
            None => false,
        }
    }

    /// Check to see if the next n tokens match the expectation.  This will not consume
    /// the tokens.  Returns OK if everything matches, and an error if it does not.
    pub fn check_tokens(&self, want: &[Token]) -> Result<(), TokenError> {
        let got = self.peek_n(want.len());
        if got.len() != want.len() {
            return Err(TokenError::UnexpectedEOF);
        }
        for (want_tok, got_tok) in want.iter().zip(&got) {
            if got_tok != want_tok {
                return Err(TokenError::UnexpectedToken(
                    got_tok.clone(),
                    want_tok.token_text(),
                ));
            }
        }
        Ok(())
    }

    /// Check to see if the next n tokens match the expectation.  This will not consume
    /// the tokens.  Returns OK if everything matches, and an error if it does not.
    pub fn check_token_types(&self, want: &[&str]) -> Result<(), TokenError> {
        let got = self.peek_n(want.len());
        if got.len() != want.len() {
            return Err(TokenError::UnexpectedEOF);
        }
        for (want_text, got_tok) in want.iter().zip(&got) {
            if got_tok.token_text() != *want_text {
                return Err(TokenError::UnexpectedType(
                    got_tok.clone(),
                    (*want_text).to_owned(),
                ));
            }
        }
        Ok(())
    }

    /// Skip the next token if it's a semi colon.  This is to handle the optional nature of
    /// semicolons in the language.
    pub fn skip_semi(&mut self) {
        if let Some(Token::Semicolon) = self.peek() {
            self.next();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::lex::token::Token;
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

        assert_eq!(stream.peek(), Some(Token::Identifier("test".to_owned())));
        assert_eq!(stream.next(), Some(Token::Identifier("test".to_owned())));

        // consume the rest.
        assert_eq!(stream.next(), Some(Token::Equals));
        assert_eq!(stream.next(), Some(Token::Proc));
        assert_eq!(stream.next(), Some(Token::LParen));
        assert_eq!(stream.next(), Some(Token::RParen));

        // now things should be empty.
        assert_eq!(stream.peek(), None);
        assert_eq!(stream.peek_n(2), vec![]);
        assert_eq!(stream.next(), None);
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

        stream.next();
        stream.next();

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

        let want = "proc";
        assert!(stream.expect_next_type(want).is_ok());

        let want = "proc";
        assert!(stream.expect_next_type(want).is_err());
    }

    #[test]
    fn test_next_types() {
        let tokens = vec![Token::Proc, Token::Identifier("bar".to_owned())];

        let stream = TokenStream::new(tokens);

        let want = vec!["proc", "identifier"];
        assert!(stream.check_token_types(&want).is_ok());

        let want = vec!["proc", "baz"];
        assert!(stream.check_token_types(&want).is_err());
    }

    #[test]
    fn test_restore_stream() {
        let tokens = vec![
            Token::Proc,
            Token::Identifier("bar".to_owned()),
            Token::Equals,
        ];

        let mut stream = TokenStream::new(tokens);
        let taken = stream.get_next(2);
        assert_eq!(taken.len(), 2);
        assert_eq!(stream.len(), 1);
        assert_eq!(
            taken,
            vec![Token::Proc, Token::Identifier("bar".to_owned())]
        );

        stream.restore(&taken);
        assert_eq!(stream.len(), 3);
        assert_eq!(stream.peek(), Some(Token::Proc));
    }
}
