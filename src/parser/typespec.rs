//! Parse CLU type specifications.

use super::{
    ListDelimiter, ParseError, SyntaxExpectation,
    ast::{Decl, FieldSpec, TypeSpec},
    parse_comma_list, unexpected_syntax,
};
use crate::error::ResultExt;
use crate::lex::{Token, TokenStream, token::TokenKind};

/// Returns `true` if `token` is a reserved CLU type keyword (as opposed to a type identifier).
pub(super) fn is_type_keyword(token: &Token) -> bool {
    matches!(
        token,
        Token::Null
            | Token::Bool
            | Token::Int
            | Token::Real
            | Token::Char
            | Token::String
            | Token::Any
            | Token::Array
            | Token::Sequence
            | Token::Record
            | Token::Oneof
            | Token::Variant
            | Token::Struct
            | Token::Proctype
            | Token::Itertype
            | Token::Rep
            | Token::Cvt
    )
}

/// Parse a CLU type specification: a reserved type name, a parameterized type, or a type's identifier.
pub fn parse_typespec(ts: &mut TokenStream) -> Result<TypeSpec, ParseError> {
    let span = ts.current_span();
    let tok = ts
        .peek()
        .ok_or_else(|| ParseError::UnexpectedEOF.at(span))?
        .clone();
    if !is_type_keyword(&tok) && !matches!(tok, Token::Identifier(_)) {
        return Err(ParseError::ExpectedTypeSpecifier { got: tok }.at(span));
    }
    ts.advance();
    let result = match tok {
        Token::Int => Ok(TypeSpec::Int),
        Token::Real => Ok(TypeSpec::Real),
        Token::Bool => Ok(TypeSpec::Bool),
        Token::Null => Ok(TypeSpec::Null),
        Token::Char => Ok(TypeSpec::Char),
        Token::String => Ok(TypeSpec::String),
        Token::Any => Ok(TypeSpec::Any),
        Token::Proctype => {
            ts.expect_next(&Token::LParen)?;
            let args = super::parse_optional_comma_list(ts, ListDelimiter::Paren, parse_typespec)?;
            let (returns, signals) = super::module::parse_outputs(ts, &Token::Returns)?;
            Ok(TypeSpec::Procedure(Box::new(super::ast::ProcedureType {
                args,
                returns,
                signals,
            })))
        }
        Token::Itertype => {
            ts.expect_next(&Token::LParen)?;
            let args = super::parse_optional_comma_list(ts, ListDelimiter::Paren, parse_typespec)?;
            let (yields, signals) = super::module::parse_outputs(ts, &Token::Yields)?;
            Ok(TypeSpec::Iterator(Box::new(super::ast::IteratorType {
                args,
                yields,
                signals,
            })))
        }
        Token::Array => parse_element_type(ts).map(TypeSpec::Array),
        Token::Sequence => parse_element_type(ts).map(TypeSpec::Sequence),
        Token::Record => parse_field_spec_list(ts).map(TypeSpec::Record),
        Token::Oneof => parse_field_spec_list(ts).map(TypeSpec::Oneof),
        Token::Variant => parse_field_spec_list(ts).map(TypeSpec::Variant),
        Token::Struct => parse_field_spec_list(ts).map(TypeSpec::Struct),
        Token::Identifier(name) if ts.eat_if(&Token::LBracket) => {
            let actuals = parse_comma_list(
                ts,
                ListDelimiter::Bracket,
                super::expression::parse_constant_parameter,
            )?;
            Ok(TypeSpec::Instance(name, actuals))
        }
        Token::Identifier(name) => Ok(TypeSpec::Named(name)),
        Token::Rep => Ok(TypeSpec::Rep),
        Token::Cvt => Ok(TypeSpec::Cvt),
        _ => unreachable!("checked for a type keyword or identifier above"),
    };
    result.at(span)
}

/// Parse `[ type_spec ]`, shared by `array` and `sequence` type specs and `force`.
pub(super) fn parse_element_type(ts: &mut TokenStream) -> Result<Box<TypeSpec>, ParseError> {
    ts.expect_next(&Token::LBracket)?;
    let typ = parse_typespec(ts)?;
    ts.expect_next(&Token::RBracket)?;
    Ok(Box::new(typ))
}

/// Parse `[ field_spec, ... ]`, shared by `record`, `struct`, `oneof`, and `variant` type specs.
pub(super) fn parse_field_spec_list(ts: &mut TokenStream) -> Result<Vec<FieldSpec>, ParseError> {
    ts.expect_next(&Token::LBracket)?;
    parse_comma_list(ts, ListDelimiter::Bracket, parse_field_spec)
}

fn parse_field_spec(ts: &mut TokenStream) -> Result<FieldSpec, ParseError> {
    let (names, typ) = parse_typed_names(ts)?;
    Ok(FieldSpec { names, typ })
}

/// Parse a single `idn, ... : type_spec` declaration.
pub(super) fn parse_decl(ts: &mut TokenStream) -> Result<Decl, ParseError> {
    let (names, typ) = parse_typed_names(ts)?;
    Ok(Decl { names, typ })
}

/// Parse `name, ... : type_spec`, shared by declarations and `<field-spec>` entries.
fn parse_typed_names(ts: &mut TokenStream) -> Result<(Vec<String>, TypeSpec), ParseError> {
    let names = parse_field_names(ts)?;
    let typ = parse_typespec(ts)?;
    Ok((names, typ))
}

/// Parse `name, ... :`, shared by declarations, `<field-spec>`, and `<field>` entries.
pub(super) fn parse_field_names(ts: &mut TokenStream) -> Result<Vec<String>, ParseError> {
    let mut names = vec![parse_identifier(ts)?];
    while ts.eat_if(&Token::Comma) {
        names.push(parse_identifier(ts)?);
    }
    if !ts.eat_if(&Token::Colon) {
        return Err(unexpected_syntax(ts, SyntaxExpectation::CommaOrColon));
    }
    Ok(names)
}

pub(super) fn parse_identifier(ts: &mut TokenStream) -> Result<String, ParseError> {
    match ts.expect_next_type(TokenKind::Identifier)? {
        Token::Identifier(name) => Ok(name),
        _ => unreachable!("expect_next_type guarantees Token::Identifier"),
    }
}
