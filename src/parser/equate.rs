//! Parse equates, which bind a name to a type, type set or constant expression at the start of a module or
//! body.

use crate::error::ResultExt;
use crate::lex::{Token, TokenStream};

use super::{ParseError, SyntaxExpectation, ast, cover, expression::parse_constant};

/// Parse the `{ equate }` list at the start of a body or routine body.
/// equate = idn "=" (constant | type_set)
pub(super) fn parse_equate_list(
    ts: &mut TokenStream,
) -> Result<Vec<ast::SpannedEquate>, ParseError> {
    let mut equates = vec![];
    while let [Token::Identifier(name), Token::Equals] = ts.peek_n(2) {
        if super::definition_header(ts) {
            break;
        }
        equates.push(parse_equate(ts, name.clone())?);
    }
    Ok(equates)
}

/// Parse an equate file, which is an `<equate-list>` running to the end of the file.
pub fn parse_equate_file(ts: &mut TokenStream) -> Result<Vec<ast::SpannedEquate>, Vec<ParseError>> {
    let mut parser = super::Parser::new(ts);
    let mut equates = vec![];
    while !parser.ts.is_empty() && !parser.at_limit() {
        let ts = &mut *parser.ts;
        let start = ts.position();
        let error = match ts.peek_n(2) {
            [Token::Identifier(name), Token::Equals] if super::definition_header(ts) => {
                ParseError::ModuleInEquateFile(name.clone()).at(ts.current_span())
            }
            [Token::Identifier(name), Token::Equals] => match parse_equate(ts, name.clone()) {
                Ok(equate) => {
                    equates.push(equate);
                    continue;
                }
                Err(error) => error,
            },
            _ => super::unexpected_syntax(ts, SyntaxExpectation::Equate),
        };
        parser.record(error);
        if !parser.at_limit() {
            resume_equates(parser.ts, start);
        }
    }
    parser.finish(equates)
}

fn resume_equates(ts: &mut TokenStream, start: usize) {
    ts.rewind(start);
    // A misplaced definition can contain both semicolons and local equates.
    // If its closer is missing, fall back to normal equate recovery.
    if let [Token::Identifier(name), _, kind] = ts.peek_n(3)
        && super::definition_header(ts)
    {
        let name = name.clone();
        let cluster = *kind == Token::Cluster;
        let mut same_name_routine = false;
        ts.advance();
        while !ts.is_empty() {
            if super::closes_definition(ts.peek_n(3), &name) {
                if !same_name_routine || !super::module::later_cluster_end(ts, &name) {
                    ts.advance();
                    ts.advance();
                    ts.skip_semi();
                    return;
                }
                same_name_routine = false;
            }
            if super::definition_header(ts) {
                if !cluster || super::module::starts_next_cluster(ts.peek_n(4)) {
                    break;
                }
                same_name_routine =
                    matches!(ts.peek(), Some(Token::Identifier(routine)) if routine == &name);
            }
            ts.advance();
        }
        ts.rewind(start);
    }
    let mut depth = 0usize;
    while let Some(token) = ts.peek() {
        match token {
            Token::Semicolon if depth == 0 => {
                ts.advance();
                break;
            }
            Token::Identifier(_)
                if ts.position() > start
                    && (super::definition_header(ts)
                        || (depth == 0 && matches!(ts.peek_n(2), [_, Token::Equals]))) =>
            {
                break;
            }
            Token::LParen | Token::LBracket | Token::LBrace => depth += 1,
            Token::RParen | Token::RBracket | Token::RBrace => depth = depth.saturating_sub(1),
            _ => {}
        }
        ts.advance();
    }
}

pub(super) fn parse_equate(
    ts: &mut TokenStream,
    name: String,
) -> Result<ast::SpannedEquate, ParseError> {
    let start_span = ts.current_span();
    ts.advance();
    ts.advance();
    let value = if ts.is_next(&Token::LBrace) {
        ast::Constant::TypeSet(Box::new(super::module::parse_type_set(ts)?))
    } else {
        parse_constant(ts).at(start_span)?
    };
    let span = cover([start_span, ts.previous_span()]);
    ts.skip_semi();
    Ok(ast::Spanned::new(ast::Equate { name, value }, span))
}
