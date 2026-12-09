//! Parse modules and their top-level procedures.
//! Clusters and iterators are not yet supported.

use crate::lex::{token::TokenKind, Token, TokenStream};

use super::{
    ast::{self, Module},
    body::parse_routine_body,
    equate::parse_module_equate_list,
    parse_parenthesized_list,
    typespec::{parse_identifier, parse_typespec},
    ParseError, SyntaxExpectation,
};

/// This is the normal way and the normal entry point for compiling a CLU program
/// It takes in a token stream and returns either the AST entry for the module that is
/// being compiled or a parser error that blocks the compiler from continuing.
pub fn parse_module(ts: &mut TokenStream) -> Result<Module, ParseError> {
    let equates = parse_module_equate_list(ts)?;
    if !equates.is_empty() && ts.is_empty() {
        return Err(ParseError::UnexpectedEOF.at(ts.current_span()));
    }

    let mut components = vec![];
    while !ts.is_empty() {
        let component_span = ts.current_span();
        ts.check_token_types(&[TokenKind::Identifier, TokenKind::Equals, TokenKind::Proc])?;

        let Some(Token::Identifier(module_name)) = ts.advance().cloned() else {
            unreachable!("checked above");
        };
        ts.advance(); // `=`
        ts.advance(); // `proc`

        let module = parse_proc(ts, module_name)?;
        components.push(ast::Spanned::new(module, component_span));
    }
    Ok(Module {
        equates,
        components,
    })
}

/// Parse a procedure definition with its signature and body.
fn parse_proc(ts: &mut TokenStream, name: String) -> Result<ast::TopLevelItem, ParseError> {
    ts.expect_next(&Token::LParen)?;
    let args = parse_arg_list(ts)?;
    ts.expect_next(&Token::RParen)?;

    let returns = if ts.eat_if(&Token::Returns) {
        parse_parenthesized_list(ts, parse_typespec)?
    } else {
        Vec::new()
    };
    let signals = if ts.eat_if(&Token::Signals) {
        parse_parenthesized_list(ts, parse_exception_spec)?
    } else {
        Vec::new()
    };
    ts.skip_semi();

    let body = parse_routine_body(ts)?;

    ts.expect_next(&Token::End)?;
    match ts.advance().cloned() {
        Some(Token::Identifier(end_name)) if end_name == name => {}
        Some(Token::Identifier(got)) => {
            return Err(ParseError::EndNameMismatch {
                expected: name,
                got,
            });
        }
        Some(got) => {
            return Err(ParseError::UnexpectedToken {
                got,
                want: TokenKind::Identifier,
            });
        }
        None => return Err(ParseError::UnexpectedEOF),
    }
    ts.skip_semi();

    Ok(ast::TopLevelItem::Procedure(ast::Procedure {
        name,
        arg_list: args,
        returns,
        signals,
        body,
    }))
}

/// Parse one `name [ ( type_spec, ... ) ]` entry of a signals clause.
fn parse_exception_spec(ts: &mut TokenStream) -> Result<ast::ExceptionSpec, ParseError> {
    let name = parse_identifier(ts)?;
    let types = if ts.peek() == Some(&Token::LParen) {
        parse_parenthesized_list(ts, parse_typespec)?
    } else {
        Vec::new()
    };
    Ok(ast::ExceptionSpec { name, types })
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
