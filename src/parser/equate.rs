//! Parse equates, which bind a name to a constant expression at the start of a body.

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
        let name = name.clone();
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
        equates.push(ast::Spanned::new(ast::Equate { name, value }, span));
    }
    Ok(equates)
}
