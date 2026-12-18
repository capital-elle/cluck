//! Parse modules and their top-level procedures, iterators and clusters.

use crate::lex::{token::TokenKind, Token, TokenStream};

use super::{
    ast::{self, Module},
    body::{parse_own_vars, parse_routine_body},
    cover,
    equate::parse_module_equate_list,
    parse_comma_list, parse_parenthesized_list,
    typespec::{parse_identifier, parse_typespec},
    unexpected_syntax, ListDelimiter, ParseError, SyntaxExpectation,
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
        ts.check_token_types(&[TokenKind::Identifier, TokenKind::Equals])?;
        let module_name = parse_identifier(ts)?;
        ts.advance(); // `=`

        let module = if ts.eat_if(&Token::Proc) {
            ast::TopLevelItem::Procedure(parse_proc(ts, module_name)?)
        } else if ts.eat_if(&Token::Iter) {
            ast::TopLevelItem::Iterator(parse_iter(ts, module_name)?)
        } else if ts.eat_if(&Token::Cluster) {
            ast::TopLevelItem::Cluster(parse_cluster(ts, module_name)?)
        } else {
            return Err(unexpected_syntax(ts, SyntaxExpectation::ProcIterOrCluster));
        };
        components.push(ast::Spanned::new(module, component_span));
    }
    Ok(Module {
        equates,
        components,
    })
}

/// Parse a cluster definition after `name = cluster`:
/// cluster      = idn "=" "cluster" [parms] "is" idn, ... [where] cluster_body "end" idn
/// cluster_body = { equate } "rep" "=" type_spec { equate } { own_var } routine { routine }
fn parse_cluster(ts: &mut TokenStream, name: String) -> Result<ast::Cluster, ParseError> {
    let parameters = parse_parameters(ts)?;
    ts.expect_next(&Token::Is)?;
    let mut operations = vec![parse_spanned_identifier(ts)?];
    while ts.eat_if(&Token::Comma) {
        operations.push(parse_spanned_identifier(ts)?);
    }
    let restrictions = parse_where(ts)?;
    ts.skip_semi();

    let mut equates = parse_module_equate_list(ts)?;
    let rep_span = ts.current_span();
    ts.expect_next(&Token::Rep)?;
    ts.expect_next(&Token::Equals)?;
    let rep_type = parse_typespec(ts)?;
    let rep = ast::Spanned::new(rep_type, cover([rep_span, ts.previous_span()]));
    ts.skip_semi();
    equates.extend(parse_module_equate_list(ts)?);
    let own_vars = parse_own_vars(ts)?;

    let mut routines = vec![];
    loop {
        let routine_span = ts.current_span();
        let routine_name = parse_identifier(ts)?;
        ts.expect_next(&Token::Equals)?;
        let routine = if ts.eat_if(&Token::Proc) {
            ast::Routine::Procedure(parse_proc(ts, routine_name)?)
        } else if ts.eat_if(&Token::Iter) {
            ast::Routine::Iterator(parse_iter(ts, routine_name)?)
        } else {
            return Err(unexpected_syntax(ts, SyntaxExpectation::ProcOrIter));
        };
        routines.push(ast::Spanned::new(routine, routine_span));
        if ts.is_next(&Token::End) {
            break;
        }
    }

    parse_end_name(ts, &name)?;
    Ok(ast::Cluster {
        name,
        parameters,
        restrictions,
        operations,
        equates,
        rep,
        own_vars,
        routines,
    })
}

fn parse_spanned_identifier(ts: &mut TokenStream) -> Result<ast::Spanned<String>, ParseError> {
    let span = ts.current_span();
    let name = parse_identifier(ts)?;
    Ok(ast::Spanned::new(name, span))
}

fn parse_parameters(ts: &mut TokenStream) -> Result<Vec<ast::Parameter>, ParseError> {
    if !ts.eat_if(&Token::LBracket) {
        return Ok(vec![]);
    }
    parse_comma_list(ts, ListDelimiter::Bracket, |ts| {
        let mut names = vec![parse_spanned_identifier(ts)?];
        while ts.eat_if(&Token::Comma) {
            names.push(parse_spanned_identifier(ts)?);
        }
        ts.expect_next(&Token::Colon)?;
        let kind = if ts.eat_if(&Token::Type) {
            ast::ParameterKind::Type
        } else {
            ast::ParameterKind::Constant(parse_typespec(ts)?)
        };
        Ok(ast::Parameter { names, kind })
    })
}

fn parse_where(ts: &mut TokenStream) -> Result<Vec<ast::Restriction>, ParseError> {
    let mut restrictions = vec![];
    if !ts.eat_if(&Token::Where) {
        return Ok(restrictions);
    }
    loop {
        let parameter = parse_spanned_identifier(ts)?;
        let kind = if ts.eat_if(&Token::In) {
            if ts.is_next(&Token::LBrace) {
                ast::RestrictionKind::InLiteral(parse_type_set(ts)?)
            } else if matches!(ts.peek(), Some(Token::Identifier(_))) {
                ast::RestrictionKind::InNamed(parse_spanned_identifier(ts)?)
            } else {
                return Err(unexpected_syntax(ts, SyntaxExpectation::TypeSet));
            }
        } else if ts.eat_if(&Token::Has) {
            ast::RestrictionKind::Has(parse_operation_decls(ts)?)
        } else {
            return Err(unexpected_syntax(ts, SyntaxExpectation::HasOrIn));
        };
        restrictions.push(ast::Restriction { parameter, kind });
        if !ts.eat_if(&Token::Comma) {
            return Ok(restrictions);
        }
    }
}

pub(super) fn parse_type_set(ts: &mut TokenStream) -> Result<ast::TypeSet, ParseError> {
    ts.expect_next(&Token::LBrace)?;
    let binder = parse_spanned_identifier(ts)?;
    ts.expect_next(&Token::Or)?;
    let subject = parse_spanned_identifier(ts)?;
    if subject.node != binder.node {
        return Err(ParseError::TypeSetNameMismatch {
            expected: binder.node,
            got: subject.node,
        }
        .at(subject.span));
    }
    ts.expect_next(&Token::Has)?;
    let declarations = parse_operation_decls(ts)?;
    ts.skip_semi();
    let equates = super::equate::parse_equate_list(ts)?;
    ts.expect_next(&Token::RBrace)?;
    Ok(ast::TypeSet {
        binder,
        declarations,
        equates,
    })
}

fn parse_operation_decls(ts: &mut TokenStream) -> Result<Vec<ast::OperationDecl>, ParseError> {
    let mut declarations = vec![];
    loop {
        let mut operations = vec![];
        loop {
            operations.push(ast::OperationName {
                name: parse_spanned_identifier(ts)?,
                arguments: super::expression::parse_constant_parameters(ts)?,
            });
            if !ts.eat_if(&Token::Comma) {
                break;
            }
        }
        ts.expect_next(&Token::Colon)?;
        declarations.push(ast::OperationDecl {
            operations,
            typ: parse_typespec(ts)?,
        });
        if matches!(
            ts.peek_n(3),
            [Token::Comma, Token::Identifier(_), Token::Has | Token::In]
        ) || !ts.eat_if(&Token::Comma)
        {
            return Ok(declarations);
        }
    }
}

struct RoutineParts {
    parameters: Vec<ast::Parameter>,
    restrictions: Vec<ast::Restriction>,
    arg_list: Vec<ast::Decl>,
    results: Vec<ast::TypeSpec>,
    signals: Vec<ast::ExceptionSpec>,
    body: ast::RoutineBody,
}

/// Parse a procedure definition with its signature and body (CLU §13.1).
fn parse_proc(ts: &mut TokenStream, name: String) -> Result<ast::Procedure, ParseError> {
    let parts = parse_routine_parts(ts, &name, &Token::Returns)?;
    Ok(ast::Procedure {
        name,
        parameters: parts.parameters,
        restrictions: parts.restrictions,
        arg_list: parts.arg_list,
        returns: parts.results,
        signals: parts.signals,
        body: parts.body,
    })
}

/// Parse an iterator definition with its signature and body (CLU §13.2).
fn parse_iter(ts: &mut TokenStream, name: String) -> Result<ast::Iter, ParseError> {
    let parts = parse_routine_parts(ts, &name, &Token::Yields)?;
    Ok(ast::Iter {
        name,
        parameters: parts.parameters,
        restrictions: parts.restrictions,
        arg_list: parts.arg_list,
        yields: parts.results,
        signals: parts.signals,
        body: parts.body,
    })
}

fn parse_routine_parts(
    ts: &mut TokenStream,
    name: &str,
    results_keyword: &Token,
) -> Result<RoutineParts, ParseError> {
    let parameters = parse_parameters(ts)?;
    ts.expect_next(&Token::LParen)?;
    let arg_list = parse_arg_list(ts)?;
    ts.expect_next(&Token::RParen)?;

    let (results, signals) = parse_outputs(ts, results_keyword)?;
    let restrictions = parse_where(ts)?;
    ts.skip_semi();

    let body = parse_routine_body(ts)?;

    parse_end_name(ts, name)?;
    Ok(RoutineParts {
        parameters,
        restrictions,
        arg_list,
        results,
        signals,
        body,
    })
}

/// Parse `end name [;]`, where `name` must match the name the definition was opened with.
fn parse_end_name(ts: &mut TokenStream, name: &str) -> Result<(), ParseError> {
    ts.expect_next(&Token::End)?;
    match ts.advance().cloned() {
        Some(Token::Identifier(end_name)) if end_name == name => {}
        Some(Token::Identifier(got)) => {
            return Err(ParseError::EndNameMismatch {
                expected: name.to_owned(),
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
    Ok(())
}

pub(super) fn parse_outputs(
    ts: &mut TokenStream,
    results_keyword: &Token,
) -> Result<(Vec<ast::TypeSpec>, Vec<ast::ExceptionSpec>), ParseError> {
    let results = if ts.eat_if(results_keyword) {
        parse_parenthesized_list(ts, parse_typespec)?
    } else {
        Vec::new()
    };
    let signals = if ts.eat_if(&Token::Signals) {
        parse_parenthesized_list(ts, parse_exception_spec)?
    } else {
        Vec::new()
    };
    Ok((results, signals))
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
