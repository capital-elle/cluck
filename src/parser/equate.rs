//! Parse equates, which bind a name to a constant expression at the start of a module or body.

use crate::lex::{SourceSpan, Token, TokenStream};

use super::{ast, expression::parse_expression, ParseError};

/// Parse the `{ equate }` list at the start of a body or routine body.
/// equate = idn "=" expression
/// Only constant-expression equates are parsed here; type and type-set equates are not yet
/// supported.
pub(super) fn parse_equate_list(
    ts: &mut TokenStream,
) -> Result<Vec<ast::SpannedEquate>, ParseError> {
    let mut equates = vec![];
    while let [Token::Identifier(name), Token::Equals] = ts.peek_n(2) {
        equates.push(parse_equate(ts, name.clone())?);
    }
    Ok(equates)
}

/// Parse leading module equates up to the first procedure header.
pub(super) fn parse_module_equate_list(
    ts: &mut TokenStream,
) -> Result<Vec<ast::SpannedEquate>, ParseError> {
    let mut equates = vec![];
    while let [Token::Identifier(name), Token::Equals] = ts.peek_n(2) {
        match ts.peek_n(3) {
            [_, _, Token::Proc] => break,
            // `iter` and `cluster` are CLU reserved words not yet lexed as keywords; stopping here
            // lets `parse_module` report `expected proc` at the header instead of misparsing them
            // as equate expressions.
            [_, _, Token::Identifier(kind)] if kind == "iter" || kind == "cluster" => break,
            _ => {}
        }
        equates.push(parse_equate(ts, name.clone())?);
    }
    Ok(equates)
}

fn parse_equate(ts: &mut TokenStream, name: String) -> Result<ast::SpannedEquate, ParseError> {
    let start_span = ts.current_span();
    ts.advance();
    ts.advance();
    let value = parse_expression(ts).map_err(|error| error.at(start_span))?;
    let end_span = ts.previous_span();
    let span = [start_span, value.span, end_span]
        .into_iter()
        .flatten()
        .reduce(SourceSpan::cover);
    ts.skip_semi();
    Ok(ast::Spanned::new(ast::Equate { name, value }, span))
}
