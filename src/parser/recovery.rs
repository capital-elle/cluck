//! Find the next place a routine body can resume after a syntax error.

use crate::lex::{Token, TokenStream, token::TokenKind};

use super::{ParseError, Parser, definition_header};

pub(super) enum Resume {
    Statement,
    Equate,
    Heading(Token),
}

impl Parser<'_> {
    pub(super) fn unexpected_in_body(&mut self) {
        if let Some(got) = self.ts.peek() {
            self.record(
                ParseError::UnexpectedToken {
                    got: got.clone(),
                    want: TokenKind::End,
                }
                .at(self.ts.current_span()),
            );
        }
    }

    pub(super) fn recover_unexpected_statement(&mut self) {
        let start = self.ts.position();
        self.unexpected_in_body();
        // In `x: q = proc ()`, the preceding declaration succeeded by
        // taking the next routine's name as its type.
        if self.ts.is_next(&Token::Equals) && start > 0 && !self.at_limit() {
            self.ts.rewind(start - 1);
            if super::definition_header(self.ts) {
                return;
            }
            self.ts.advance();
        }
        match self.ts.peek() {
            Some(Token::Except | Token::Resignal) => return,
            Some(Token::When | Token::Tag | Token::Others) => {
                self.resume(start, Resume::Heading(Token::Colon))
            }
            Some(Token::ElseIf) => self.resume(start, Resume::Heading(Token::Then)),
            _ => self.resume(start, Resume::Statement),
        };
    }

    pub(super) fn at_body_end(&self) -> bool {
        match self.ts.peek() {
            None | Some(Token::End) => true,
            Some(Token::Else | Token::ElseIf) => self.branches.contains(&TokenKind::If),
            Some(Token::Tag) => self.branches.contains(&TokenKind::Tagcase),
            Some(Token::When) => self.branches.contains(&TokenKind::Except),
            Some(Token::Others) => self
                .branches
                .iter()
                .any(|kind| matches!(kind, TokenKind::Tagcase | TokenKind::Except)),
            _ => definition_header(self.ts),
        }
    }

    /// Parse after the opening keyword. Keep the first body token when the
    /// delimiter is missing. The first `tag` belongs to the arm parser.
    pub(super) fn heading<T>(
        &mut self,
        delimiter: Token,
        parse: impl FnOnce(&mut TokenStream) -> Result<T, ParseError>,
    ) -> Option<T> {
        let start = self.ts.position() - 1;
        match parse(self.ts) {
            Ok(value) => {
                if delimiter == Token::Tag && self.ts.is_next(&Token::Tag) {
                    return Some(value);
                }
                if let Err(error) = self.ts.expect_next(&delimiter) {
                    self.record(error.into());
                    let body = self.ts.position();
                    let starts_body = self.ts.peek().is_some_and(|token| {
                        matches!(token, Token::Identifier(_)) || super::starts_statement(token)
                    });
                    // In `if not empty(s) then` the real delimiter wins. In
                    // `if ready work()` keep the call as the first statement.
                    if delimiter == Token::Tag || !starts_body {
                        self.resume(start, Resume::Heading(delimiter));
                    } else if delimiter == Token::Colon {
                        self.skip_arm_label();
                    } else if !self.resume(start, Resume::Heading(delimiter))
                        && self.ts.position() > body
                    {
                        self.ts.rewind(body);
                    }
                }
                Some(value)
            }
            Err(error) => {
                self.record(error);
                self.resume(start, Resume::Heading(delimiter));
                None
            }
        }
    }

    /// A missing comma or arm keyword can leave `name: return` where a
    /// declaration could start. Preserve `name: type` for the body.
    pub(super) fn skip_arm_label(&mut self) {
        if !self.at_limit()
            && let [Token::Identifier(_), Token::Colon, next] = self.ts.peek_n(3)
            && !matches!(next, Token::Identifier(_))
            && !super::typespec::is_type_keyword(next)
        {
            self.ts.advance();
            self.ts.advance();
        }
    }

    /// Return whether we reached the heading's delimiter.
    pub(super) fn resume(&mut self, start: usize, goal: Resume) -> bool {
        if self.at_limit() {
            return false;
        }
        // A trial may have rewound before the error. Replay the prefix only to
        // count brackets and find definition headers swallowed by expressions.
        let failed = self.ts.attempted_position().max(start + 1);
        self.ts.rewind(start);
        let mut depth = 0usize;
        let mut after_selector = false;
        let mut after_comma = false;
        while let Some(token) = self.ts.peek() {
            if self.ts.position() > start && definition_header(self.ts) {
                break;
            }
            if self.ts.position() >= failed {
                if let Resume::Heading(delimiter) = &goal
                    && token == delimiter
                    && (*delimiter != Token::Colon || depth == 0)
                {
                    if *delimiter != Token::Tag {
                        self.ts.advance();
                    }
                    return true;
                }
                if *token == Token::Semicolon && (depth == 0 || !matches!(goal, Resume::Equate)) {
                    self.ts.advance();
                    if let Resume::Heading(delimiter) = &goal
                        && *delimiter != Token::Tag
                    {
                        return self.ts.eat_if(delimiter);
                    }
                    break;
                }
                let field = after_selector
                    && matches!(
                        self.ts.peek_n(2),
                        [_, Token::RParen | Token::RBrace | Token::RBracket]
                    );
                if matches!(
                    token,
                    Token::End
                        | Token::Else
                        | Token::ElseIf
                        | Token::When
                        | Token::Tag
                        | Token::Others
                        | Token::Except
                        | Token::Resignal
                ) || (!field && (super::statement_keyword(token) || *token == Token::Own))
                    || (depth == 0
                        && !after_selector
                        && !after_comma
                        && starts_item(self.ts, &goal))
                {
                    break;
                }
            }
            after_selector = matches!(token, Token::Dot | Token::Dollar);
            after_comma = *token == Token::Comma;
            match token {
                Token::LParen | Token::LBracket | Token::LBrace => depth += 1,
                Token::RParen | Token::RBracket | Token::RBrace => depth = depth.saturating_sub(1),
                _ => {}
            }
            self.ts.advance();
        }
        false
    }
}

// A call can be part of the broken expression. Look for declarations,
// assignments, or another equate while still in the equate list.
fn starts_item(ts: &TokenStream, goal: &Resume) -> bool {
    let mut tokens = ts.peek_n(ts.len());
    while let [Token::Identifier(_), next, rest @ ..] = tokens {
        match next {
            Token::Comma => tokens = rest,
            Token::Assign => return true,
            Token::Colon => return !matches!(goal, Resume::Heading(Token::Colon)),
            Token::Equals => return matches!(goal, Resume::Equate),
            _ => break,
        }
    }
    false
}
