/// Functionality related to parsing modules.  These include the module itself, but also the
/// various top-level definitions that can be found in a module.  i.e procedures, clusters, and
/// iterators.
use crate::lex::{Token, TokenStream};
use crate::parser::ast::Module;
use crate::parser::typespec::parse_typespec;
use crate::parser::{ast, map_ts_error, ParseError};

use super::routine::parse_routine_body;

/// This is the normal way and the normal entry point for compiling a CLU program
/// It takes in a token stream and returns either the AST entry for the module that is
/// being compiled or a parser error that blocks the compiler from continuing.
pub fn parse_module(ts: &mut TokenStream) -> Result<Module, ParseError> {
    // TODO -- Handle equates at the start of the module.  Not yet supported.

    let mut components = vec![];
    while !ts.is_empty() {
        ts.check_token_types(&[
            "identifier",
            Token::Equals.token_text(),
            Token::Proc.token_text(),
        ])
        .map_err(map_ts_error)?;

        // We know the next three tokens are valid since we just checked them.
        let module_name = match ts.advance().unwrap().clone() {
            Token::Identifier(name) => name,
            _ => unreachable!(),
        };

        ts.advance(); // Skip the equals sign.

        let module_type = ts.advance().unwrap().clone();
        let module = match module_type {
            Token::Proc => parse_proc(&module_name, ts),
            _ => Err(ParseError::UnexpectedToken {
                got: module_type,
                want: "proc".to_owned(),
            }),
        }?;
        components.push(module);
    }
    //TODO: Check to make sure that the stream is empty.
    Ok(Module {
        component: components,
    })
}

fn parse_proc(name: &str, ts: &mut TokenStream) -> Result<ast::TopLevelItem, ParseError> {
    ts.expect_next(&Token::LParen).map_err(map_ts_error)?;
    let args = parse_arg_list(ts)?;
    ts.expect_next(&Token::RParen).map_err(map_ts_error)?;

    let mut returns = Vec::new();
    if ts.is_next(&Token::Returns) {
        ts.advance();
        ts.expect_next(&Token::LParen).map_err(map_ts_error)?;
        // For now we only allow a single type.
        let return_type = parse_typespec(ts)?;
        returns.push(return_type);
        ts.expect_next(&Token::RParen).map_err(map_ts_error)?;
    }
    ts.skip_semi();

    let body = parse_routine_body(ts)?;

    // finish up
    ts.expect_next(&Token::End).map_err(map_ts_error)?;
    let end_name = ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone();
    if let Token::Identifier(end_name) = end_name {
        if end_name != name {
            return Err(ParseError::EndNameMismatch {
                expected: name.to_owned(),
                got: end_name,
            });
        }
    } else {
        return Err(ParseError::UnexpectedToken {
            got: end_name,
            want: "identifier".to_owned(),
        });
    }
    ts.skip_semi();

    Ok(ast::TopLevelItem::Procedure(ast::Procedure {
        name: name.to_owned(),
        arg_list: args,
        returns,
        body,
    }))
}

fn parse_arg_list(ts: &mut TokenStream) -> Result<Vec<ast::Decl>, ParseError> {
    let mut token = ts.peek().ok_or(ParseError::UnexpectedEOF)?.clone();
    let mut ids = vec![];
    let mut decls = vec![];
    while token != Token::RParen {
        let name = match ts.advance().unwrap().clone() {
            Token::Identifier(name) => name,
            _ => {
                return Err(ParseError::UnexpectedToken {
                    got: token,
                    want: "identifier".to_owned(),
                })
            }
        };
        ids.push(name);
        token = ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone();
        match token {
            Token::Colon => {
                let type_spec: ast::TypeSpec = parse_typespec(ts)?;
                decls.push(ast::Decl {
                    names: std::mem::take(&mut ids),
                    typ: type_spec,
                });
                ts.eat_if(&Token::Comma);
            }
            Token::Comma => {
                token = ts.peek().ok_or(ParseError::UnexpectedEOF)?.clone();
                continue;
            }
            _ => {
                return Err(ParseError::UnexpectedToken {
                    got: token,
                    want: "comma or colon".to_owned(),
                })
            }
        }
        token = ts.peek().ok_or(ParseError::UnexpectedEOF)?.clone();
    }
    Ok(decls)
}
