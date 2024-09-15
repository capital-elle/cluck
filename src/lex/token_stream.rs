use std::collections::VecDeque;

use crate::lex::token::Token;

/// A TokenStream is, as its name suggests, a stream of tokens.  This will be used to work with the
/// tokens in the parser phase to generate the AST.  It provides look-ahead functionality so that
/// we can better understand how to transition in the grammar.
pub struct TokenStream {
    tokens: VecDeque<Token>,
}

impl TokenStream {
    pub fn new(tokens: Vec<Token>) -> TokenStream {
        TokenStream {
            tokens: tokens.into(),
        }
    }

    ///
    pub fn next(&mut self) -> Option<Token> {
        self.tokens.pop_front()
    }

    /// Return the next token without consuming it.
    pub fn peek(&self) -> Option<Token> {
        let front = self.tokens.front();
        match front {
            Some(t) => Some(t.clone()),
            None => None,
        }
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

    pub fn empty(&self) -> bool {
        self.tokens.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use crate::lex::token::Token;
    use crate::lex::token_stream::TokenStream;
    use insta::{assert_debug_snapshot, assert_snapshot};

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
        assert!(!stream.empty());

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
        assert!(stream.empty());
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

        assert!(stream.empty());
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

        assert!(stream.empty());
    }
}
