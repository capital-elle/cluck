//! Parse modules and their top-level procedures.
//! Clusters and iterators are not yet supported.

use crate::lex::{token::TokenKind, Token, TokenStream};
use crate::parser::ast::Module;
use crate::parser::typespec::parse_typespec;
use crate::parser::{ast, ParseError, SyntaxExpectation};

use super::routine::parse_routine_body;

/// This is the normal way and the normal entry point for compiling a CLU program
/// It takes in a token stream and returns either the AST entry for the module that is
/// being compiled or a parser error that blocks the compiler from continuing.
pub fn parse_module(ts: &mut TokenStream) -> Result<Module, ParseError> {
    // TODO -- Handle equates at the start of the module.  Not yet supported.

    let mut components = vec![];
    while !ts.is_empty() {
        let component_span = ts.current_span();
        ts.check_token_types(&[TokenKind::Identifier, TokenKind::Equals, TokenKind::Proc])?;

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
                want: TokenKind::Proc,
            }),
        }?;
        components.push(ast::Spanned::new(module, component_span));
    }
    //TODO: Check to make sure that the stream is empty.
    Ok(Module { components })
}

/// Parse a procedure definition with its signature and body.
fn parse_proc(name: &str, ts: &mut TokenStream) -> Result<ast::TopLevelItem, ParseError> {
    ts.expect_next(&Token::LParen)?;
    let args = parse_arg_list(ts)?;
    ts.expect_next(&Token::RParen)?;

    let mut returns = Vec::new();
    if ts.is_next(&Token::Returns) {
        ts.advance();
        ts.expect_next(&Token::LParen)?;
        // For now we only allow a single type.
        let return_type = parse_typespec(ts)?;
        returns.push(return_type);
        ts.expect_next(&Token::RParen)?;
    }
    ts.skip_semi();

    let body = parse_routine_body(ts)?;

    // finish up
    ts.expect_next(&Token::End)?;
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
            want: TokenKind::Identifier,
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

/// Parse a procedure's argument list, handling multi-name declarations.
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
                    want: TokenKind::Identifier,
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
                return Err(ParseError::UnexpectedSyntax {
                    got: token,
                    want: SyntaxExpectation::CommaOrColon,
                })
            }
        }
        token = ts.peek().ok_or(ParseError::UnexpectedEOF)?.clone();
    }
    Ok(decls)
}
