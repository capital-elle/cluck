//! Functionality related to parsing statements.  This includes the various types of statements that
//! CLU supports.

use crate::lex::{token::TokenKind, Token, TokenStream};

use super::{
    ast,
    body::parse_body,
    cover,
    expression::{parse_expression, try_parse_primary},
    parse_parenthesized_list,
    typespec::parse_typespec,
    unexpected_syntax, ParseError, SyntaxExpectation,
};

/// Parse a single statement from the token stream, returning `None` at end of block.
pub fn parse_statement(ts: &mut TokenStream) -> Result<Option<ast::SpannedStatement>, ParseError> {
    let span = ts.current_span();
    let statement = parse_statement_inner(ts).map_err(|error| error.at(span))?;
    if statement.is_some() {
        ts.skip_semi();
    }
    Ok(statement.map(|node| ast::Spanned::new(node, span)))
}

/// Parse a statement's contents without span tracking.
fn parse_statement_inner(ts: &mut TokenStream) -> Result<Option<ast::Statement>, ParseError> {
    let Some(next) = ts.peek() else {
        return Ok(None);
    };
    let statement = match next {
        Token::Return => {
            ts.advance();
            parse_return(ts)?
        }
        Token::If => {
            ts.advance();
            parse_if(ts)?
        }
        Token::While => {
            ts.advance();
            parse_while(ts)?
        }
        Token::Break => {
            ts.advance();
            ast::Statement::Break
        }
        Token::Continue => {
            ts.advance();
            ast::Statement::Continue
        }
        Token::Begin => {
            ts.advance();
            ast::Statement::Block(parse_body_then_end(ts)?)
        }
        Token::Own => {
            return Err(ParseError::ParseFailed(
                "own variables must appear after the equates at the start of a routine body"
                    .to_owned(),
            ));
        }
        _ => return parse_primary_statement(ts),
    };
    Ok(Some(statement))
}

/// After `return`: optional `( expression, ... )`.
fn parse_return(ts: &mut TokenStream) -> Result<ast::Statement, ParseError> {
    let exprs = if ts.is_next(&Token::LParen) {
        parse_parenthesized_list(ts, parse_expression)?
    } else {
        vec![]
    };
    Ok(ast::Statement::Return(exprs))
}

/// After `if`: `condition "then" body { "elseif" condition "then" body } [ "else" body ] "end"`.
fn parse_if(ts: &mut TokenStream) -> Result<ast::Statement, ParseError> {
    let (condition, then_body) = parse_conditional_branch(ts)?;
    let mut elseif_branches = vec![];
    while ts.eat_if(&Token::ElseIf) {
        elseif_branches.push(parse_conditional_branch(ts)?);
    }
    let mut else_body = if ts.eat_if(&Token::Else) {
        Some(parse_body(ts)?)
    } else {
        None
    };
    ts.expect_next(&Token::End)?;

    // Build nested `If` nodes from the last `elseif` backward so each sits in the prior branch's
    // `else`. Each synthetic `If` keeps its condition's span to match existing diagnostics.
    for (elseif_condition, elseif_body) in elseif_branches.into_iter().rev() {
        let span = elseif_condition.span;
        let nested = ast::Statement::If {
            condition: elseif_condition,
            then: elseif_body,
            else_: else_body,
        };
        else_body = Some(ast::Body {
            equates: vec![],
            statements: vec![ast::Spanned::new(nested, span)],
        });
    }

    Ok(ast::Statement::If {
        condition,
        then: then_body,
        else_: else_body,
    })
}

/// Parse `expression "then" body` for an `if` or `elseif` branch.
fn parse_conditional_branch(
    ts: &mut TokenStream,
) -> Result<(ast::SpannedExpression, ast::Body), ParseError> {
    let condition = parse_expression(ts)?;
    ts.expect_next(&Token::Then)?;
    let body = parse_body(ts)?;
    Ok((condition, body))
}

/// After `while`: `expression "do" body "end"`.
fn parse_while(ts: &mut TokenStream) -> Result<ast::Statement, ParseError> {
    let condition = parse_expression(ts)?;
    ts.expect_next(&Token::Do)?;
    let body = parse_body_then_end(ts)?;
    Ok(ast::Statement::While { condition, body })
}

/// Parse `body "end"`, used by `while` and `begin` blocks.
fn parse_body_then_end(ts: &mut TokenStream) -> Result<ast::Body, ParseError> {
    let body = parse_body(ts)?;
    ts.expect_next(&Token::End)?;
    Ok(body)
}

/// Dispatch a simple statement by the outermost form of its leading primary.
fn parse_primary_statement(ts: &mut TokenStream) -> Result<Option<ast::Statement>, ParseError> {
    let Some(primary) = try_parse_primary(ts)? else {
        return Ok(None);
    };
    let statement = match primary.node {
        ast::Primary::Identifier(name) => process_identifier(ts, name)?,
        ast::Primary::Invocation { target, args } => ast::Statement::Invocation {
            target: *target,
            args,
        },
        ast::Primary::Index { target, index } => {
            ts.expect_next(&Token::Assign)?;
            ast::Statement::ElementUpdate {
                target: *target,
                index: *index,
                value: parse_expression(ts)?,
            }
        }
        ast::Primary::Nil
        | ast::Primary::BoolLiteral(_)
        | ast::Primary::IntLiteral(_)
        | ast::Primary::RealLiteral(_)
        | ast::Primary::CharLiteral(_)
        | ast::Primary::StringLiteral(_)
        | ast::Primary::TypeOperation { .. }
        | ast::Primary::ArrayConstructor { .. } => {
            return Err(ParseError::ParseFailed(
                "expected an invocation or an element update".to_owned(),
            ));
        }
    };
    Ok(Some(statement))
}

/// Parse a declaration or assignment after its first identifier.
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
            let rhs_span = cover([rhs_start, ts.previous_span()]);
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
    if !ts.eat_if(&Token::Colon) {
        return Err(unexpected_syntax(ts, SyntaxExpectation::CommaOrColon));
    }
    let typ = parse_typespec(ts)?;
    Ok(ast::Decl { names, typ })
}

fn parse_identifier(ts: &mut TokenStream) -> Result<String, ParseError> {
    match ts.expect_next_type(TokenKind::Identifier)? {
        Token::Identifier(name) => Ok(name),
        _ => unreachable!("expect_next_type guarantees Token::Identifier"),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_statement;
    use crate::lex::token::lex_src_or_die;
    use crate::lex::TokenStream;
    use crate::parser::ast::{Expression, Primary, Statement};
    use crate::parser::parse_module;
    use crate::testing::utils::spanned_stream;

    #[test]
    fn statement_position_calls_can_chain() {
        let tokens = lex_src_or_die("start_up = proc()\n  f()();\nend start_up");
        let mut token_stream = TokenStream::new(tokens);

        assert!(parse_module(&mut token_stream).is_ok());
    }

    #[test]
    fn elseif_branches_keep_their_condition_spans_and_else_order() {
        let source =
            "if a then return(1) elseif bb then return(2) elseif ccc then return(3) else return(4) end";
        let statement = parse_statement(&mut spanned_stream(source))
            .expect("if statement should parse")
            .expect("statement should be present");

        let return_literal = |body: &crate::parser::ast::Body| match &body.statements[0].node {
            Statement::Return(vals) => match vals[0].node {
                Expression::Primary(Primary::IntLiteral(n)) => n,
                ref other => panic!("expected int literal, got {other:?}"),
            },
            other => panic!("expected return statement, got {other:?}"),
        };

        let outer_span = statement.span.expect("outer if span");
        assert_eq!((outer_span.start.offset, outer_span.end.offset), (0, 2));

        let Statement::If {
            then: outer_then,
            else_: Some(first_else),
            ..
        } = &statement.node
        else {
            panic!("expected first elseif branch");
        };
        assert_eq!(return_literal(outer_then), 1);

        let first_elseif = &first_else.statements[0];
        let first_span = first_elseif.span.expect("first elseif span");
        assert_eq!(
            (first_span.start.offset, first_span.end.offset),
            (source.find("bb").unwrap(), source.find("bb").unwrap() + 2)
        );

        let Statement::If {
            then: first_then,
            else_: Some(second_else),
            ..
        } = &first_elseif.node
        else {
            panic!("expected second elseif branch");
        };
        assert_eq!(return_literal(first_then), 2);

        let second_elseif = &second_else.statements[0];
        let second_span = second_elseif.span.expect("second elseif span");
        assert_eq!(
            (second_span.start.offset, second_span.end.offset),
            (source.find("ccc").unwrap(), source.find("ccc").unwrap() + 3)
        );

        let Statement::If {
            then: second_then,
            else_: Some(final_else),
            ..
        } = &second_elseif.node
        else {
            panic!("expected final else branch");
        };
        assert_eq!(return_literal(second_then), 3);
        assert_eq!(return_literal(final_else), 4);
    }
}
