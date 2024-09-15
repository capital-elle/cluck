/// Functionality related to parsing modules.  These include the module itself, but also the
/// various top-level definitions that can be found in a module.  i.e procedures, clusters, and
/// iterators.
use crate::lex::{Token, TokenStream};
use crate::parser::ast::Module;
use crate::parser::{ast, ParseError};
use std::f32::consts::E;

pub fn parse_module(ts: &mut TokenStream) -> Result<ast::Module, ParseError> {
    // TODO -- Handle equates at the start of the module.  Not yet supported.

    let first_tokens = ts.get_next(3);
    if first_tokens.len() < 3 {
        return Err(ParseError::UnexpectedEOF);
    }
    let module_name = &first_tokens[0];

    if first_tokens[1] != Token::Equals {
        return Err(ParseError::UnexpectedToken {
            got: first_tokens[1].clone(),
            want: "=".to_owned(),
        });
    }

    Ok(ast::Module {
        component: ast::TopLevelItem::Placeholder,
    })
}
