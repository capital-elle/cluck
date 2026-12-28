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
        if let [_, _, Token::Proc | Token::Iter | Token::Cluster] = ts.peek_n(3) {
            break;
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
    let value = if ts.is_next(&Token::LBrace) {
        ast::Constant::TypeSet(Box::new(super::module::parse_type_set(ts)?))
    } else {
        parse_constant(ts).at(start_span)?
    };
    let span = cover([start_span, ts.previous_span()]);
    ts.skip_semi();
    Ok(ast::Spanned::new(ast::Equate { name, value }, span))
}
