//! Functionality related to parsing statements.  This includes the various types of statements that
//! CLU supports.

use crate::error::ResultExt;
use crate::lex::{SourceSpan, Token, TokenStream, token::TokenKind};

use super::{
    ListDelimiter, ParseError, Parser, SyntaxExpectation, ast,
    body::{parse_body, parse_branch_body},
    cover,
    expression::{parse_expression, try_parse_primary},
    parse_comma_list, parse_parenthesized_list,
    recovery::Resume,
    typespec::{parse_decl, parse_identifier, parse_typespec},
    unexpected_syntax,
};

/// Consume `except` and `resignal` even when their statement was dropped.
pub fn parse_statement(parser: &mut Parser) -> Result<Option<ast::SpannedStatement>, ParseError> {
    let start = parser.ts.position();
    let span = parser.ts.current_span();
    let mut statement = match parse_basic_statement(parser) {
        Ok(None) if parser.ts.position() == start => {
            parser.recover_unexpected_statement();
            None
        }
        Err(error) => {
            parser.record(error);
            parser.resume(start, Resume::Statement);
            None
        }
        Ok(statement) => statement,
    };
    while !parser.at_limit() {
        if parser.ts.eat_if(&Token::Except) {
            let ExceptHandlers { handlers, others } = parse_except_handlers(parser).at(span)?;
            parser.ts.skip_semi();
            statement = statement.map(|stmt| {
                ast::Spanned::new(
                    ast::Statement::Except {
                        statement: Box::new(stmt),
                        handlers,
                        others,
                    },
                    span,
                )
            });
        } else if parser.ts.eat_if(&Token::Resignal) {
            let names_span = parser.ts.previous_span();
            let start = parser.ts.position() - 1;
            let names = match parse_name_list(parser.ts).at(span) {
                Ok(names) => names,
                Err(error) => {
                    parser.record(error);
                    parser.resume(start, Resume::Statement);
                    statement = None;
                    continue;
                }
            };
            parser.ts.skip_semi();
            statement = statement.map(|stmt| {
                ast::Spanned::new(
                    ast::Statement::Resignal {
                        statement: Box::new(stmt),
                        names: ast::Spanned::new(names, names_span),
                    },
                    span,
                )
            });
        } else {
            break;
        }
    }
    Ok(statement)
}

/// Parse a statement without any `except` suffix. An own variable is one of these, since it
/// can't have handlers attached.
pub(super) fn parse_basic_statement(
    parser: &mut Parser,
) -> Result<Option<ast::SpannedStatement>, ParseError> {
    let span = parser.ts.current_span();
    let start = parser.ts.position();
    let statement = parse_statement_inner(parser).at(span)?;
    if !parser.at_limit() && parser.ts.position() > start {
        parser.ts.skip_semi();
    }
    Ok(statement.map(|node| ast::Spanned::new(node, span)))
}

/// Parse a statement's contents without span tracking.
fn parse_statement_inner(parser: &mut Parser) -> Result<Option<ast::Statement>, ParseError> {
    if super::definition_header(parser.ts) {
        return Ok(None);
    }
    let Some(next) = parser.ts.peek() else {
        return Ok(None);
    };
    let statement = match next {
        Token::Return => {
            parser.ts.advance();
            parse_return(parser.ts)?
        }
        Token::Yield => {
            parser.ts.advance();
            ast::Statement::Yield(parse_opt_expression_tuple(parser.ts)?)
        }
        Token::Signal => {
            parser.ts.advance();
            ast::Statement::Signal {
                name: parse_identifier(parser.ts)?,
                values: parse_opt_expression_tuple(parser.ts)?,
            }
        }
        Token::Exit => {
            parser.ts.advance();
            ast::Statement::Exit {
                name: parse_identifier(parser.ts)?,
                values: parse_opt_expression_tuple(parser.ts)?,
            }
        }
        Token::If => {
            parser.ts.advance();
            return parse_if(parser);
        }
        Token::For => {
            parser.ts.advance();
            return parse_for(parser);
        }
        Token::While => {
            parser.ts.advance();
            return parse_while(parser);
        }
        Token::Tagcase => {
            parser.ts.advance();
            return parse_tagcase(parser);
        }
        Token::Break => {
            parser.ts.advance();
            ast::Statement::Break
        }
        Token::Continue => {
            parser.ts.advance();
            ast::Statement::Continue
        }
        Token::Begin => {
            parser.ts.advance();
            let opened = parser.ts.previous_span();
            ast::Statement::Block(parse_body_then_end(parser, TokenKind::Begin, opened)?)
        }
        Token::Own => {
            return Err(ParseError::ParseFailed(
                "own variables must appear after the equates at the start of a routine body"
                    .to_owned(),
            ));
        }
        _ => return parse_primary_statement(parser.ts),
    };
    Ok(Some(statement))
}

/// After `return`: optional `( expression, ... )`.
fn parse_return(ts: &mut TokenStream) -> Result<ast::Statement, ParseError> {
    Ok(ast::Statement::Return(parse_opt_expression_tuple(ts)?))
}

/// An optional `( expression, ... )`, as `return` and `signal` take.
fn parse_opt_expression_tuple(
    ts: &mut TokenStream,
) -> Result<Vec<ast::SpannedExpression>, ParseError> {
    if ts.is_next(&Token::LParen) {
        parse_parenthesized_list(ts, parse_expression)
    } else {
        Ok(vec![])
    }
}

/// After `if`: `condition "then" body { "elseif" condition "then" body } [ "else" body ] "end"`.
fn parse_if(parser: &mut Parser) -> Result<Option<ast::Statement>, ParseError> {
    let opened = parser.ts.previous_span();
    let (condition, then_body) = parse_conditional_branch(parser)?;
    let mut elseif_branches = vec![];
    while parser.ts.eat_if(&Token::ElseIf) {
        elseif_branches.push(parse_conditional_branch(parser)?);
    }
    let mut else_body = if parser.ts.eat_if(&Token::Else) {
        Some(parse_body(parser)?)
    } else {
        None
    };
    parser.finish_block(TokenKind::If, opened)?;

    // Build nested `If` nodes from the last `elseif` backward so each sits in the prior branch's
    // `else`. Each synthetic `If` keeps its condition's span to match existing diagnostics.
    for (elseif_condition, elseif_body) in elseif_branches.into_iter().rev() {
        let Some(elseif_condition) = elseif_condition else {
            return Ok(None);
        };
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

    Ok(condition.map(|condition| ast::Statement::If {
        condition,
        then: then_body,
        else_: else_body,
    }))
}

/// Parse `expression "then" body` for an `if` or `elseif` branch.
fn parse_conditional_branch(
    parser: &mut Parser,
) -> Result<(Option<ast::SpannedExpression>, ast::Body), ParseError> {
    let condition = parser.heading(Token::Then, parse_expression);
    let body = parse_branch_body(parser, TokenKind::If)?;
    Ok((condition, body))
}

fn parse_for(parser: &mut Parser) -> Result<Option<ast::Statement>, ParseError> {
    let opened = parser.ts.previous_span();
    let heading = parser.heading(Token::Do, parse_for_heading);
    let body = parse_body_then_end(parser, TokenKind::For, opened)?;
    Ok(heading.map(|(bindings, call)| ast::Statement::For {
        bindings,
        call,
        body,
    }))
}

fn parse_for_heading(
    ts: &mut TokenStream,
) -> Result<(ast::ForBindings, ast::Spanned<ast::Primary>), ParseError> {
    let bindings = if ts.is_next(&Token::In) {
        ast::ForBindings::Declarations(vec![])
    } else {
        let names = parse_name_list(ts)?;
        if ts.eat_if(&Token::Colon) {
            let typ = parse_typespec(ts)?;
            let mut decls = vec![ast::Decl { names, typ }];
            while ts.eat_if(&Token::Comma) {
                decls.push(parse_decl(ts)?);
            }
            ast::ForBindings::Declarations(decls)
        } else {
            ast::ForBindings::Existing(names)
        }
    };
    ts.expect_next(&Token::In)?;
    let span = ts.current_span();
    let call = try_parse_primary(ts)?
        .filter(|call| matches!(call.node, ast::Primary::Invocation { .. }))
        .ok_or_else(|| {
            ParseError::ParseFailed("expected an iterator invocation after 'in'".to_owned())
                .at(span)
        })?;
    Ok((bindings, call))
}

fn parse_while(parser: &mut Parser) -> Result<Option<ast::Statement>, ParseError> {
    let opened = parser.ts.previous_span();
    let condition = parser.heading(Token::Do, parse_expression);
    let body = parse_body_then_end(parser, TokenKind::While, opened)?;
    Ok(condition.map(|condition| ast::Statement::While { condition, body }))
}

fn parse_tagcase(parser: &mut Parser) -> Result<Option<ast::Statement>, ParseError> {
    let opened = parser.ts.previous_span();
    let subject = parser.heading(Token::Tag, parse_expression);
    recover_before_arms(parser, TokenKind::Tagcase, Token::Tag)?;
    let mut arms = vec![];
    while !parser.at_limit() && parser.ts.eat_if(&Token::Tag) {
        let span = parser.ts.previous_span();
        let heading = parser.heading(Token::Colon, |ts| {
            Ok((parse_name_list(ts)?, parse_opt_binding(ts)?))
        });
        let body = parse_branch_body(parser, TokenKind::Tagcase)?;
        if let Some((tags, binding)) = heading {
            arms.push(ast::Spanned::new(
                ast::TagArm {
                    tags,
                    binding,
                    body,
                },
                span,
            ));
        }
    }
    let others = if !parser.at_limit() && parser.ts.eat_if(&Token::Others) {
        let span = parser.ts.previous_span();
        parser.heading(Token::Colon, |_| Ok(()));
        Some(ast::Spanned::new(parse_body(parser)?, span))
    } else {
        None
    };
    parser.finish_block(TokenKind::Tagcase, opened)?;
    Ok(subject.map(|subject| ast::Statement::TagCase {
        subject,
        arms,
        others,
    }))
}

/// Parse an optional `"(" idn ":" type_spec ")"`, as a tag arm or an `except` statement's
/// `others` handler binds.
fn parse_opt_binding(ts: &mut TokenStream) -> Result<Option<(String, ast::TypeSpec)>, ParseError> {
    if !ts.eat_if(&Token::LParen) {
        return Ok(None);
    }
    let name = parse_identifier(ts)?;
    ts.expect_next(&Token::Colon)?;
    let typ = parse_typespec(ts)?;
    ts.expect_next(&Token::RParen)?;
    Ok(Some((name, typ)))
}

/// Parse `body "end"`, used by `for`, `while` and `begin` blocks.
fn parse_body_then_end(
    parser: &mut Parser,
    keyword: TokenKind,
    opened: Option<SourceSpan>,
) -> Result<ast::Body, ParseError> {
    let body = parse_body(parser)?;
    parser.finish_block(keyword, opened)?;
    Ok(body)
}

// A missing first arm can leave statements before the next tag or handler.
// Keep them inside this block so its end cannot close the enclosing body.
fn recover_before_arms(
    parser: &mut Parser,
    owner: TokenKind,
    arm: Token,
) -> Result<(), ParseError> {
    if !parser.at_limit()
        && !parser.at_body_end()
        && !parser.ts.is_next(&arm)
        && !parser.ts.is_next(&Token::Others)
    {
        // A tagcase heading has already reported the missing first tag.
        if owner == TokenKind::Except {
            parser.unexpected_in_body();
        }
        parser.skip_arm_label();
        parse_branch_body(parser, owner)?;
    }
    Ok(())
}

struct ExceptHandlers {
    handlers: Vec<ast::Spanned<ast::WhenHandler>>,
    others: Option<ast::Spanned<ast::OthersHandler>>,
}

/// After `except`: `{ when_handler } [ others_handler ] "end"`.
fn parse_except_handlers(parser: &mut Parser) -> Result<ExceptHandlers, ParseError> {
    let opened = parser.ts.previous_span();
    recover_before_arms(parser, TokenKind::Except, Token::When)?;
    let mut handlers = vec![];
    while !parser.at_limit() && parser.ts.is_next(&Token::When) {
        handlers.extend(parse_when_handler(parser)?);
    }
    let others = if !parser.at_limit() && parser.ts.is_next(&Token::Others) {
        parse_others_handler(parser)?
    } else {
        None
    };
    parser.finish_block(TokenKind::Except, opened)?;
    Ok(ExceptHandlers { handlers, others })
}

/// Parse `name, ...`.
fn parse_name_list(ts: &mut TokenStream) -> Result<Vec<String>, ParseError> {
    let mut names = vec![parse_identifier(ts)?];
    while ts.eat_if(&Token::Comma) {
        names.push(parse_identifier(ts)?);
    }
    Ok(names)
}

/// Parse `when name, ... [ "(" decl, ... ")" | "(" "*" ")" ] ":" body`.
fn parse_when_handler(
    parser: &mut Parser,
) -> Result<Option<ast::Spanned<ast::WhenHandler>>, ParseError> {
    let span = parser.ts.current_span();
    parser.ts.expect_next(&Token::When)?;
    let heading = parser.heading(Token::Colon, |ts| {
        let names = parse_name_list(ts)?;
        let args = if ts.eat_if(&Token::LParen) {
            if ts.eat_if(&Token::Mul) {
                ts.expect_next(&Token::RParen)?;
                ast::HandlerArgs::Ignored
            } else {
                ast::HandlerArgs::Decls(parse_comma_list(ts, ListDelimiter::Paren, parse_decl)?)
            }
        } else {
            ast::HandlerArgs::Decls(vec![])
        };
        Ok((names, args))
    });
    let body = parse_branch_body(parser, TokenKind::Except)?;
    Ok(
        heading
            .map(|(names, args)| ast::Spanned::new(ast::WhenHandler { names, args, body }, span)),
    )
}

fn parse_others_handler(
    parser: &mut Parser,
) -> Result<Option<ast::Spanned<ast::OthersHandler>>, ParseError> {
    let span = parser.ts.current_span();
    parser.ts.expect_next(&Token::Others)?;
    let binding = parser.heading(Token::Colon, parse_opt_binding);
    let body = parse_body(parser)?;
    Ok(binding.map(|var| ast::Spanned::new(ast::OthersHandler { var, body }, span)))
}

/// Dispatch a simple statement by the outermost form of its leading primary.
fn parse_primary_statement(ts: &mut TokenStream) -> Result<Option<ast::Statement>, ParseError> {
    let Some(primary) = try_parse_primary(ts)? else {
        return Ok(None);
    };
    let statement = match primary.node {
        ast::Primary::Identifier(name) => parse_identifier_statement(ts, name)?,
        ast::Primary::Invocation { target, args } => ast::Statement::Invocation {
            target: *target,
            args,
        },
        ast::Primary::Instance(name, actuals) => {
            let index = match actuals.as_slice() {
                [one] => one.node.index(),
                _ => None,
            }
            .ok_or_else(|| ParseError::ParseFailed("expected a single index".into()))?;
            ts.expect_next(&Token::Assign)?;
            ast::Statement::ElementUpdate {
                target: ast::Primary::Identifier(name),
                index: index.into_owned(),
                value: parse_expression(ts)?,
            }
        }
        ast::Primary::Index { target, index } => {
            ts.expect_next(&Token::Assign)?;
            ast::Statement::ElementUpdate {
                target: *target,
                index: *index,
                value: parse_expression(ts)?,
            }
        }
        ast::Primary::FieldSelection { target, name } => {
            ts.expect_next(&Token::Assign)?;
            ast::Statement::FieldUpdate {
                target: *target,
                name,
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
        | ast::Primary::ArrayConstructor { .. }
        | ast::Primary::FieldConstructor { .. }
        | ast::Primary::Up(_)
        | ast::Primary::Down(_)
        | ast::Primary::Force(_) => {
            return Err(ParseError::ParseFailed(
                "expected an invocation, element update, or field update".to_owned(),
            ));
        }
    };
    Ok(Some(statement))
}

/// Parse a declaration or assignment after its first identifier.
fn parse_identifier_statement(
    ts: &mut TokenStream,
    name: String,
) -> Result<ast::Statement, ParseError> {
    match ts.peek() {
        None => Err(ParseError::UnexpectedEOF),
        Some(Token::Colon) => {
            ts.advance();
            let typ = parse_typespec(ts)?;
            if ts.eat_if(&Token::Assign) {
                Ok(ast::Statement::InitializeVariable {
                    name,
                    typ,
                    exp: parse_expression(ts)?,
                })
            } else if ts.is_next(&Token::Comma) {
                parse_decl_list_init(
                    ts,
                    ast::Decl {
                        names: vec![name],
                        typ,
                    },
                )
            } else {
                Ok(ast::Statement::Decl {
                    vars: vec![name],
                    typ,
                })
            }
        }
        Some(Token::Comma) => parse_multiple_targets(ts, name),
        Some(Token::Assign) => {
            ts.advance();
            Ok(ast::Statement::Assign {
                name,
                exp: parse_expression(ts)?,
            })
        }
        Some(Token::Equals) => Err(ParseError::ParseFailed(
            "equates must appear at the start of a body".to_owned(),
        )),
        Some(_) => Err(ParseError::ParseFailed(
            "Failed to parse statement with identifier".to_owned(),
        )),
    }
}

/// Parse a statement that starts with `idn, idn, ...` — either a multi-name declaration or a
/// multiple assignment.
fn parse_multiple_targets(
    ts: &mut TokenStream,
    first: String,
) -> Result<ast::Statement, ParseError> {
    let mut names = vec![first];
    while ts.eat_if(&Token::Comma) {
        match ts.peek() {
            Some(Token::Identifier(name)) => {
                names.push(name.clone());
                ts.advance();
            }
            Some(got) => {
                return Err(ParseError::UnexpectedToken {
                    got: got.clone(),
                    want: TokenKind::Identifier,
                }
                .at(ts.current_span()));
            }
            None => return Err(ParseError::UnexpectedEOF),
        }
    }

    match ts.peek() {
        None => Err(ParseError::UnexpectedEOF),
        Some(Token::Colon) => {
            ts.advance();
            let typ = parse_typespec(ts)?;
            // Unlike a single-name declaration (`x: T := e`), multiple names sharing a type can
            // only be initialized through a declaration-list invocation (`a, b: T := f()`).
            if ts.is_next(&Token::Comma) || ts.is_next(&Token::Assign) {
                parse_decl_list_init(ts, ast::Decl { names, typ })
            } else {
                Ok(ast::Statement::Decl { vars: names, typ })
            }
        }
        Some(Token::Assign) => {
            ts.advance();
            parse_multi_assign(ts, names)
        }
        Some(_) => Err(unexpected_syntax(ts, SyntaxExpectation::ColonOrAssign)),
    }
}

/// The leading right-hand-side item of a multi-target assignment or declaration-list initializer.
/// A lone, unparenthesized invocation can supply multiple return values; any other expression (or
/// any comma-separated list) supplies one value per expression.
enum AssignedRhsHead {
    Invocation {
        target: ast::Primary,
        args: Vec<ast::SpannedExpression>,
    },
    Expression(ast::SpannedExpression),
}

fn parse_assigned_rhs_head(ts: &mut TokenStream) -> Result<AssignedRhsHead, ParseError> {
    // A parenthesized call is an expression, not the invocation the grammar requires.
    let starts_with_paren = ts.is_next(&Token::LParen);
    let first = parse_expression(ts)?;
    match first.node {
        ast::Expression::Primary(ast::Primary::Invocation { target, args })
            if !starts_with_paren && !ts.is_next(&Token::Comma) =>
        {
            Ok(AssignedRhsHead::Invocation {
                target: *target,
                args,
            })
        }
        node => Ok(AssignedRhsHead::Expression(ast::Spanned::new(
            node, first.span,
        ))),
    }
}

fn parse_multi_assign(
    ts: &mut TokenStream,
    names: Vec<String>,
) -> Result<ast::Statement, ParseError> {
    match parse_assigned_rhs_head(ts)? {
        AssignedRhsHead::Invocation { target, args } => Ok(ast::Statement::MultiAssignInvocation {
            names,
            target,
            args,
        }),
        AssignedRhsHead::Expression(first) => {
            let mut exps = vec![first];
            while ts.eat_if(&Token::Comma) {
                exps.push(parse_expression(ts)?);
            }
            Ok(ast::Statement::MultiAssign { names, exps })
        }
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
    match parse_assigned_rhs_head(ts)? {
        AssignedRhsHead::Invocation { target, args } => Ok(ast::Statement::DeclInitInvocation {
            decls,
            target,
            args,
        }),
        AssignedRhsHead::Expression(_) => {
            // Parse and discard any trailing expressions so later syntax errors take priority and
            // the rejected span covers the whole right-hand side without retaining the ASTs.
            while ts.eat_if(&Token::Comma) {
                parse_expression(ts)?;
            }
            let rhs_span = cover([rhs_start, ts.previous_span()]);
            Err(ParseError::ParseFailed(
                "a declaration list can only be initialized by an invocation".to_owned(),
            )
            .at(rhs_span))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_basic_statement, parse_statement};
    use crate::lex::token::lex_src_or_die;
    use crate::lex::{Token, TokenStream};
    use crate::parser::ast::{Expression, Primary, Statement};
    use crate::parser::{ParseError, Parser, SyntaxExpectation, parse_module};
    use crate::testing::utils::spanned_stream;

    #[test]
    fn statement_position_calls_can_chain() {
        let tokens = lex_src_or_die("start_up = proc()\n  f()();\nend start_up");
        let mut token_stream = TokenStream::new(tokens);

        assert!(parse_module(&mut token_stream).is_ok());
    }

    #[test]
    fn elseif_branches_keep_their_condition_spans_and_else_order() {
        let source = "if a then return(1) elseif bb then return(2) elseif ccc then return(3) else return(4) end";
        let statement = parse_statement(&mut Parser::new(&mut spanned_stream(source)))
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

    #[test]
    fn multiple_target_separator_error_leaves_token_unconsumed() {
        let source = "a, b = 1, 2";
        let mut ts = spanned_stream(source);
        let err = parse_basic_statement(&mut Parser::new(&mut ts))
            .expect_err("expected colon or assign error");
        let eq_offset = source.find('=').unwrap();

        match err {
            ParseError::Located { error, span } => {
                assert_eq!(
                    *error,
                    ParseError::UnexpectedSyntax {
                        got: Token::Equals,
                        want: SyntaxExpectation::ColonOrAssign,
                    }
                );
                assert_eq!(
                    (span.start.offset, span.end.offset),
                    (eq_offset, eq_offset + 1)
                );
            }
            other => panic!("expected located error, got {other:?}"),
        }
        assert_eq!(ts.peek(), Some(&Token::Equals));
    }
}
