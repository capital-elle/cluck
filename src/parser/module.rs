//! Parse modules and their top-level procedures, iterators and clusters.

use crate::lex::{Token, TokenStream, token::TokenKind};

use super::{
    ListDelimiter, ParseError, Parser, SyntaxExpectation,
    ast::{self, Module},
    body::{parse_own_vars, parse_routine_body},
    cover,
    equate::parse_equate_list,
    parse_comma_list, parse_optional_comma_list, parse_parenthesized_list,
    typespec::{parse_decl, parse_identifier, parse_typespec},
    unexpected_syntax,
};

/// Parse all definitions, returning a tree only for a syntax-clean file.
pub fn parse_module(ts: &mut TokenStream) -> Result<Module, Vec<ParseError>> {
    let mut parser = Parser::new(ts);
    let mut module = Module {
        equates: vec![],
        components: vec![],
    };
    while !parser.ts.is_empty() && !parser.at_limit() {
        let start = parser.ts.position();
        if let Err(error) = parse_group(parser.ts, &mut module) {
            parser.recover(error, start, None);
            continue;
        }
        let start = parser.ts.position();
        if let Err(error) = parser.parse_item(&mut module) {
            parser.recover(error, start, None);
        }
    }
    parser.finish(module)
}

fn parse_group(ts: &mut TokenStream, module: &mut Module) -> Result<(), ParseError> {
    let group = parse_equate_list(ts)?;
    if !group.is_empty() {
        if ts.is_empty() {
            return Err(ParseError::UnexpectedEOF.at(ts.current_span()));
        }
        module.equates.push(ast::EquateGroup {
            before: module.components.len(),
            equates: group,
        });
    }

    Ok(())
}

impl Parser<'_> {
    fn parse_item(&mut self, module: &mut Module) -> Result<(), ParseError> {
        let ts = &mut *self.ts;
        let span = ts.current_span();
        if matches!(ts.peek_n(2), [Token::Identifier(_), Token::Cluster]) {
            // Keep the cluster boundary even when its '=' is missing.
            let name = parse_identifier(ts)?;
            self.record(
                ParseError::UnexpectedToken {
                    got: Token::Cluster,
                    want: TokenKind::Equals,
                }
                .at(self.ts.current_span()),
            );
            if !self.at_limit() {
                self.ts.advance();
                self.parse_cluster(name);
            }
            return Ok(());
        }
        ts.check_token_types(&[TokenKind::Identifier, TokenKind::Equals])?;
        let name = parse_identifier(ts)?;
        ts.advance();
        let item = if ts.eat_if(&Token::Proc) {
            ast::TopLevelItem::Procedure(parse_proc(self, name)?)
        } else if ts.eat_if(&Token::Iter) {
            ast::TopLevelItem::Iterator(parse_iter(self, name)?)
        } else if ts.eat_if(&Token::Cluster) {
            let Some(cluster) = self.parse_cluster(name) else {
                return Ok(());
            };
            ast::TopLevelItem::Cluster(cluster)
        } else {
            return Err(unexpected_syntax(ts, SyntaxExpectation::ProcIterOrCluster));
        };
        module.components.push(ast::Spanned::new(item, span));
        Ok(())
    }

    fn recover(&mut self, error: ParseError, start: usize, cluster: Option<&str>) {
        self.record(error);
        if self.at_limit() {
            return;
        }
        // An expression may have consumed the next definition's name and '='.
        // Skip the failed item's first token so we never retry its own header.
        self.ts.rewind(start);
        // A failed routine can still have a matching closer even when its keyword is wrong.
        let mut same_name = matches!(self.ts.peek(), Some(Token::Identifier(name)) if Some(name.as_str()) == cluster);
        self.ts.advance();
        while !self.ts.is_empty() && !super::definition_header(self.ts) {
            if let Some(name) = cluster
                && super::closes_definition(self.ts.peek_n(3), name)
            {
                // Only treat this as the routine's closer if the cluster has its own.
                if !same_name || !later_cluster_end(self.ts, name) {
                    break;
                }
                same_name = false;
            }
            self.ts.advance();
        }
    }

    fn parse_cluster(&mut self, name: String) -> Option<ast::Cluster> {
        let start = self.ts.position() - 1;
        let mut cluster = match parse_cluster_heading(self, &name) {
            Ok(cluster) => Some(cluster),
            Err(error) => {
                self.recover(error, start, Some(&name));
                None
            }
        };
        let mut recovering = cluster.is_none();
        while !self.at_limit() {
            let start = self.ts.position();
            if recovering && self.ts.is_empty() {
                break;
            }
            if self.ts.is_next(&Token::End) {
                if !recovering
                    && cluster.as_ref().is_some_and(|c| c.routines.is_empty())
                    && let Err(error) = self.ts.check_token_types(&[TokenKind::Identifier])
                {
                    self.record(error.into());
                }
                if !self.at_limit()
                    && let Err(error) = parse_end_name(self.ts, &name)
                {
                    self.recover(error, start, None);
                }
                break;
            }
            if starts_next_cluster(self.ts.peek_n(4)) {
                if !recovering && let Err(error) = self.ts.expect_next(&Token::End) {
                    self.record(error.into());
                }
                break;
            }
            match self.within(&name, parse_routine) {
                Ok(routine) => {
                    if let Some(cluster) = &mut cluster {
                        cluster.routines.push(routine);
                    }
                    recovering = false;
                }
                Err(error) => {
                    self.recover(error, start, Some(&name));
                    recovering = true;
                }
            }
        }
        cluster
    }
}

// Inside a cluster, treat `name = cluster ()` as a malformed routine so we
// can report "expected proc or iter" and still find the enclosing cluster's end.
pub(super) fn starts_next_cluster(tokens: &[Token]) -> bool {
    matches!(
        tokens,
        [Token::Identifier(_), Token::Equals, Token::Cluster, ..]
    ) && !matches!(tokens.get(3), Some(Token::LParen))
}

pub(super) fn later_cluster_end(ts: &TokenStream, name: &str) -> bool {
    let remaining = ts.peek_n(ts.len());
    for i in 1..remaining.len() {
        let tokens = &remaining[i..];
        if starts_next_cluster(tokens) {
            return false;
        }
        if super::closes_definition(tokens, name) {
            return true;
        }
    }
    false
}

fn parse_routine(parser: &mut Parser) -> Result<ast::Spanned<ast::Routine>, ParseError> {
    let routine_span = parser.ts.current_span();
    let routine_name = parse_identifier(parser.ts)?;
    parser.ts.expect_next(&Token::Equals)?;
    let routine = if parser.ts.eat_if(&Token::Proc) {
        ast::Routine::Procedure(parse_proc(parser, routine_name)?)
    } else if parser.ts.eat_if(&Token::Iter) {
        ast::Routine::Iterator(parse_iter(parser, routine_name)?)
    } else {
        return Err(unexpected_syntax(parser.ts, SyntaxExpectation::ProcOrIter));
    };
    Ok(ast::Spanned::new(routine, routine_span))
}

fn parse_cluster_heading(parser: &mut Parser, name: &str) -> Result<ast::Cluster, ParseError> {
    let parameters = parse_parameters(parser.ts)?;
    parser.ts.expect_next(&Token::Is)?;
    let mut operations = vec![parse_spanned_identifier(parser.ts)?];
    while parser.ts.eat_if(&Token::Comma) {
        operations.push(parse_spanned_identifier(parser.ts)?);
    }
    let restrictions = parse_where(parser.ts)?;
    parser.ts.skip_semi();

    let mut equates = parse_equate_list(parser.ts)?;
    let rep_span = parser.ts.current_span();
    parser.ts.expect_next(&Token::Rep)?;
    parser.ts.expect_next(&Token::Equals)?;
    let rep_type = parse_typespec(parser.ts)?;
    let rep = ast::Spanned::new(rep_type, cover([rep_span, parser.ts.previous_span()]));
    parser.ts.skip_semi();
    equates.extend(parse_equate_list(parser.ts)?);
    let own_vars = parse_own_vars(parser)?;

    Ok(ast::Cluster {
        name: name.to_owned(),
        parameters,
        restrictions,
        operations,
        equates,
        rep,
        own_vars,
        routines: vec![],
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
pub(super) fn parse_proc(parser: &mut Parser, name: String) -> Result<ast::Procedure, ParseError> {
    let parts = parse_routine_parts(parser, &name, &Token::Returns)?;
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
fn parse_iter(parser: &mut Parser, name: String) -> Result<ast::Iter, ParseError> {
    let parts = parse_routine_parts(parser, &name, &Token::Yields)?;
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
    parser: &mut Parser,
    name: &str,
    results_keyword: &Token,
) -> Result<RoutineParts, ParseError> {
    let parameters = parse_parameters(parser.ts)?;
    parser.ts.expect_next(&Token::LParen)?;
    let arg_list = parse_optional_comma_list(parser.ts, ListDelimiter::Paren, parse_decl)?;

    let (results, signals) = parse_outputs(parser.ts, results_keyword)?;
    let restrictions = parse_where(parser.ts)?;
    parser.ts.skip_semi();

    let body = parser.within(name, parse_routine_body)?;

    parse_end_name(parser.ts, name)?;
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
    if super::definition_header(ts) {
        return Err(
            ParseError::ParseFailed(format!("missing '{name}' after 'end'")).at(ts.current_span()),
        );
    }
    if let Some(Token::Identifier(got)) = ts.peek()
        && got != name
    {
        return Err(ParseError::EndNameMismatch {
            expected: name.to_owned(),
            got: got.clone(),
        }
        .at(ts.current_span()));
    }
    parse_identifier(ts)?;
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
