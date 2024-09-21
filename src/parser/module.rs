/// Functionality related to parsing modules.  These include the module itself, but also the
/// various top-level definitions that can be found in a module.  i.e procedures, clusters, and
/// iterators.
use crate::lex::{Token, TokenStream};
use crate::parser::ast::Module;
use crate::parser::{ast, ParseError};

/// This is the normal way and the normal entry point for compiling a CLU program
/// It takes in a token stream and returns either the AST entry for the module that is
/// being compiled or a parser error that blocks the compiler from continuing.
pub fn parse_module(ts: &mut TokenStream) -> Result<Module, ParseError> {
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
    if first_tokens[2] != Token::Proc {
        return Err(ParseError::UnexpectedToken {
            got: first_tokens[2].clone(),
            want: "proc".to_owned(),
        });
    }
    //TODO: Check to make sure that the stream is empty.
    Ok(Module {
        component: ast::TopLevelItem::Placeholder,
    })
}
