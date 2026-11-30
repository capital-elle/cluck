//! Parse CLU type specifications.

use super::{ast::TypeSpec, ParseError};
use crate::lex::{Token, TokenStream};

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
            | Token::Array
    )
}

/// Parse a CLU type specification: a reserved type name, an array type, or a type's identifier.
pub fn parse_typespec(ts: &mut TokenStream) -> Result<TypeSpec, ParseError> {
    let span = ts.current_span();
    let tok = ts
        .advance()
        .ok_or_else(|| ParseError::UnexpectedEOF.at(span))?
        .clone();
    let result = match tok {
        Token::Int => Ok(TypeSpec::Int),
        Token::Real => Ok(TypeSpec::Real),
        Token::Bool => Ok(TypeSpec::Bool),
        Token::Null => Ok(TypeSpec::Null),
        Token::Char => Ok(TypeSpec::Char),
        Token::String => Ok(TypeSpec::String),
        Token::Array => {
            ts.expect_next(&Token::LBracket)?;
            let typ = parse_typespec(ts)?;
            ts.expect_next(&Token::RBracket)?;
            Ok(TypeSpec::Array(Box::new(typ)))
        }
        Token::Identifier(name) => Ok(TypeSpec::Named(name)),
        _ => Err(ParseError::ExpectedTypeSpecifier { got: tok }),
    };
    result.map_err(|error| error.at(span))
}
