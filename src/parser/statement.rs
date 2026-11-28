//! Functionality related to parsing statements.  This includes the various types of statements that
//! CLU supports.

use std::vec;

use crate::lex::{token::TokenKind, Token, TokenStream};

use super::{
    ast,
    expression::{parse_expression, parse_suffixes, parse_type_primary},
    parse_parenthesized_list,
    typespec::parse_typespec,
    ParseError, SyntaxExpectation,
};

/// Parse a single statement from the token stream, returning `None` at end of block.
pub fn parse_statement(ts: &mut TokenStream) -> Result<Option<ast::SpannedStatement>, ParseError> {
    let span = ts.current_span();
    parse_statement_inner(ts)
        .map(|statement| statement.map(|node| ast::Spanned::new(node, span)))
        .map_err(|error| error.at(span))
}

/// Parse a statement's contents without span tracking.
fn parse_statement_inner(ts: &mut TokenStream) -> Result<Option<ast::Statement>, ParseError> {
    // Cloned because the `Token::Identifier` arm below needs to extract the owned name, and the
    // arms consume further tokens from `ts` while `next`'s data is still in use.
    let Some(next) = ts.peek().cloned() else {
        return Ok(None);
    };
    match next {
        Token::Return => {
            ts.advance();
            let exprs = if ts.is_next(&Token::LParen) {
                parse_parenthesized_list(ts, parse_expression)?
            } else {
                vec![]
            };
            ts.skip_semi();
            Ok(Some(ast::Statement::Return(exprs)))
        }
        Token::Identifier(_) if matches!(ts.peek_n(2), [_, Token::Dollar]) => {
            parse_type_statement(ts)
        }
        Token::Identifier(name) => {
            ts.advance(); // consume the identifier
            let statement = process_identifier(ts, name)?;
            ts.skip_semi();
            Ok(Some(statement))
        }
        Token::If => {
            ts.advance();
            let condition = parse_expression(ts)?;
            ts.expect_next(&Token::Then)?;
            let then_body = super::body::parse_body(ts)?;
            let mut else_body = None;
            let mut elseif_branches = vec![];
            while ts.is_next(&Token::ElseIf) {
                ts.advance();
                let condition = parse_expression(ts)?;
                ts.expect_next(&Token::Then)?;
                let body = super::body::parse_body(ts)?;
                elseif_branches.push((condition, body));
            }
            if ts.is_next(&Token::Else) {
                ts.advance();
                else_body = Some(super::body::parse_body(ts)?);
            }
            let if_stmt = build_if_statement(condition, then_body, elseif_branches, else_body)?;
            ts.expect_next(&Token::End)?;
            ts.skip_semi();
            Ok(Some(if_stmt))
        }
        Token::While => {
            ts.advance();
            let condition = parse_expression(ts)?;
            ts.expect_next(&Token::Do)?;
            let body = super::body::parse_body(ts)?;
            ts.expect_next(&Token::End)?;
            ts.skip_semi();
            Ok(Some(ast::Statement::While { condition, body }))
        }
        Token::Break => {
            ts.advance();
            ts.skip_semi();
            Ok(Some(ast::Statement::Break))
        }
        Token::Continue => {
            ts.advance();
            ts.skip_semi();
            Ok(Some(ast::Statement::Continue))
        }
        Token::Begin => {
            ts.advance();
            let body = super::body::parse_body(ts)?;
            ts.expect_next(&Token::End)?;
            ts.skip_semi();
            Ok(Some(ast::Statement::Block(body)))
        }
        Token::Own => Err(ParseError::ParseFailed(
            "own variables must appear after the equates at the start of a routine body".to_owned(),
        )),
        _ => parse_type_statement(ts),
    }
}

/// Parse a statement that starts with `TypeSpec$`, or return `None` at the end of a block.
fn parse_type_statement(ts: &mut TokenStream) -> Result<Option<ast::Statement>, ParseError> {
    match parse_type_primary(ts)? {
        Some((ast::Primary::Invocation { target, args }, _)) => {
            ts.skip_semi();
            Ok(Some(ast::Statement::Invocation {
                target: *target,
                args,
            }))
        }
        Some(_) => Err(ParseError::ParseFailed(
            "a statement that starts with a type must be an invocation".to_owned(),
        )),
        None => Ok(None),
    }
}

/// Build a nested if statement from a condition, then-body, elseif branches, and optional else-body.
fn build_if_statement(
    condition: ast::SpannedExpression,
    then_body: ast::Body,
    elseif_branches: Vec<(ast::SpannedExpression, ast::Body)>,
    else_body: Option<ast::Body>,
) -> Result<ast::Statement, ParseError> {
    // we need to build the if statement in reverse order, so we will start with the else branch
    let mut else_stmt = else_body;
    for (elseif_condition, elseif_body) in elseif_branches.into_iter().rev() {
        let span = elseif_condition.span;
        let if_stmt = ast::Statement::If {
            condition: elseif_condition,
            then: elseif_body,
            else_: else_stmt,
        };
        else_stmt = Some(ast::Body {
            equates: vec![],
            statements: vec![ast::Spanned::new(if_stmt, span)],
        });
    }
    Ok(ast::Statement::If {
        condition,
        then: then_body,
        else_: else_stmt,
    })
}

/// Parse a statement beginning with an identifier: declaration, assignment, or invocation.
fn process_identifier(ts: &mut TokenStream, name: String) -> Result<ast::Statement, ParseError> {
    let next = ts.peek().cloned().ok_or(ParseError::UnexpectedEOF)?;
    match next {
        Token::Colon => {
            ts.advance(); // consume the colon

            // This is a declaration, `identifier: type_spec := expression`, or the start of a
            // declaration list.
            let type_spec = parse_typespec(ts)?;
            if ts.is_next(&Token::Comma) {
                let first = ast::Decl {
                    names: vec![name],
                    typ: type_spec,
                };
                return parse_decl_list_init(ts, first);
            }
            if !ts.is_next(&Token::Assign) {
                return Ok(ast::Statement::Decl {
                    vars: vec![name],
                    typ: type_spec,
                });
            }

            ts.expect_next(&Token::Assign)?;

            let expression = parse_expression(ts)?;
            Ok(ast::Statement::InitializeVariable {
                name,
                typ: type_spec,
                exp: expression,
            })
        }
        Token::Comma => {
            let mut vars = vec![name];
            let mut next = next;
            while next == Token::Comma {
                ts.advance(); // consume the comma
                let tok = ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone();
                match tok {
                    Token::Identifier(name) => vars.push(name),
                    _ => {
                        return Err(ParseError::ParseFailed(
                            "Failed to parse statement with identifier".to_owned(),
                        ))
                    }
                }
                next = ts.peek().cloned().ok_or(ParseError::UnexpectedEOF)?;
            }

            match next {
                Token::Colon => {
                    ts.advance(); // consume the colon
                    let type_spec = parse_typespec(ts)?;
                    if ts.is_next(&Token::Comma) || ts.is_next(&Token::Assign) {
                        let first = ast::Decl {
                            names: vars,
                            typ: type_spec,
                        };
                        return parse_decl_list_init(ts, first);
                    }
                    Ok(ast::Statement::Decl {
                        vars,
                        typ: type_spec,
                    })
                }
                Token::Assign => {
                    ts.advance(); // consume the assign
                    let starts_with_paren = ts.is_next(&Token::LParen);
                    let first = parse_expression(ts)?;
                    if ts.eat_if(&Token::Comma) {
                        let mut exps = vec![first, parse_expression(ts)?];
                        while ts.eat_if(&Token::Comma) {
                            exps.push(parse_expression(ts)?);
                        }
                        Ok(ast::Statement::MultiAssign { names: vars, exps })
                    } else {
                        match first {
                            ast::Spanned {
                                node:
                                    ast::Expression::Primary(ast::Primary::Invocation { target, args }),
                                ..
                            } if !starts_with_paren => Ok(ast::Statement::MultiAssignInvocation {
                                names: vars,
                                target: *target,
                                args,
                            }),
                            first => Ok(ast::Statement::MultiAssign {
                                names: vars,
                                exps: vec![first],
                            }),
                        }
                    }
                }
                _ => {
                    let span = ts.current_span();
                    Err(ParseError::UnexpectedSyntax {
                        got: next,
                        want: SyntaxExpectation::ColonOrAssign,
                    }
                    .at(span))
                }
            }
        }
        Token::Assign => {
            ts.advance(); // consume the assign
            let expression = parse_expression(ts)?;
            Ok(ast::Statement::Assign {
                name,
                exp: expression,
            })
        }
        Token::LParen | Token::LBracket => {
            let (primary, _) = parse_suffixes(ts, ast::Primary::Identifier(name))?;
            let ast::Primary::Invocation { target, args } = primary else {
                return Err(ParseError::ParseFailed(
                    "an index expression cannot be used as a statement".to_owned(),
                ));
            };
            Ok(ast::Statement::Invocation {
                target: *target,
                args,
            })
        }
        Token::Equals => Err(ParseError::ParseFailed(
            "equates must appear at the start of a body".to_owned(),
        )),
        _ => Err(ParseError::ParseFailed(
            "Failed to parse statement with identifier".to_owned(),
        )),
    }
}

/// Parse the rest of `decl, ... := invocation` once its first declaration has been read.
fn parse_decl_list_init(
    ts: &mut TokenStream,
    first: ast::Decl,
) -> Result<ast::Statement, ParseError> {
    let mut decls = vec![first];
    while ts.eat_if(&Token::Comma) {
        decls.push(parse_decl(ts)?);
    }
    ts.expect_next(&Token::Assign)?;
    let rhs_start = ts.current_span();
    // A parenthesized call is an expression, not the invocation the grammar requires.
    let starts_with_paren = ts.is_next(&Token::LParen);
    let first = parse_expression(ts)?;
    let is_list = ts.is_next(&Token::Comma);
    while ts.eat_if(&Token::Comma) {
        parse_expression(ts)?;
    }
    match first.node {
        ast::Expression::Primary(ast::Primary::Invocation { target, args })
            if !starts_with_paren && !is_list =>
        {
            Ok(ast::Statement::DeclInitInvocation {
                decls,
                target: *target,
                args,
            })
        }
        _ => {
            let rhs_span = rhs_start
                .zip(ts.previous_span())
                .map(|(start, end)| start.cover(end));
            Err(ParseError::ParseFailed(
                "a declaration list can only be initialized by an invocation".to_owned(),
            )
            .at(rhs_span))
        }
    }
}

/// Parse a single `idn, ... : type_spec` declaration.
fn parse_decl(ts: &mut TokenStream) -> Result<ast::Decl, ParseError> {
    let mut names = vec![parse_identifier(ts)?];
    while ts.eat_if(&Token::Comma) {
        names.push(parse_identifier(ts)?);
    }
    let span = ts.current_span();
    match ts.advance().cloned() {
        Some(Token::Colon) => {}
        Some(got) => {
            return Err(ParseError::UnexpectedSyntax {
                got,
                want: SyntaxExpectation::CommaOrColon,
            }
            .at(span))
        }
        None => return Err(ParseError::UnexpectedEOF.at(span)),
    }
    let typ = parse_typespec(ts)?;
    Ok(ast::Decl { names, typ })
}

fn parse_identifier(ts: &mut TokenStream) -> Result<String, ParseError> {
    match ts.expect_next_type(TokenKind::Identifier)? {
        Token::Identifier(name) => Ok(name),
        _ => Err(ParseError::UnhandledCase),
    }
}

#[cfg(test)]
mod tests {
    use crate::lex::token::lex_src_or_die;
    use crate::lex::TokenStream;
    use crate::parser::parse_module;

    #[test]
    fn statement_position_calls_can_chain() {
        let tokens = lex_src_or_die("start_up = proc()\n  f()();\nend start_up");
        let mut token_stream = TokenStream::new(tokens);

        assert!(parse_module(&mut token_stream).is_ok());
    }
}
