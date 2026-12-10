//! Parse equates, which bind a name to a type or constant expression at the start of a module or
//! body.

use crate::lex::{Token, TokenStream};

use super::{ast, cover, expression::parse_constant, ParseError, SyntaxExpectation};

/// Parse the `{ equate }` list at the start of a body or routine body.
/// equate = idn "=" constant
/// Type-set equates are not yet supported.
pub(super) fn parse_equate_list(
    ts: &mut TokenStream,
) -> Result<Vec<ast::SpannedEquate>, ParseError> {
    let mut equates = vec![];
    while let [Token::Identifier(name), Token::Equals] = ts.peek_n(2) {
        equates.push(parse_equate(ts, name.clone())?);
    }
    Ok(equates)
}

/// Parse equates up to the next module or routine header, such as `name = proc`. This is the
/// equate list at the start of a module, and the lists before and after a cluster's `rep`.
pub(super) fn parse_module_equate_list(
    ts: &mut TokenStream,
) -> Result<Vec<ast::SpannedEquate>, ParseError> {
    let mut equates = vec![];
    while let [Token::Identifier(name), Token::Equals] = ts.peek_n(2) {
        match ts.peek_n(3) {
            [_, _, Token::Proc | Token::Cluster] => break,
            // `iter` is a CLU reserved word not yet lexed as a keyword; stopping here lets
            // `parse_module` report `expected proc` at the header instead of misparsing it as an
            // equate expression.
            [_, _, Token::Identifier(kind)] if kind == "iter" => break,
            _ => {}
        }
        equates.push(parse_equate(ts, name.clone())?);
    }
    Ok(equates)
}

/// Parse an equate file, which is an `<equate-list>` running to the end of the file.
pub fn parse_equate_file(ts: &mut TokenStream) -> Result<Vec<ast::SpannedEquate>, ParseError> {
    let equates = parse_module_equate_list(ts)?;
    let span = ts.current_span();
    // The module equate list stops only at a module header or a token that can't start an
    // equate.
    let error = match ts.peek_n(2) {
        [] => return Ok(equates),
        [Token::Identifier(name), Token::Equals] => ParseError::ModuleInEquateFile(name.clone()),
        [got, ..] => ParseError::UnexpectedSyntax {
            got: got.clone(),
            want: SyntaxExpectation::Equate,
        },
    };
    Err(error.at(span))
}

fn parse_equate(ts: &mut TokenStream, name: String) -> Result<ast::SpannedEquate, ParseError> {
    let start_span = ts.current_span();
    ts.advance();
    ts.advance();
    let value = parse_constant(ts).map_err(|error| error.at(start_span))?;
    let span = cover([start_span, ts.previous_span()]);
    ts.skip_semi();
    Ok(ast::Spanned::new(ast::Equate { name, value }, span))
}
