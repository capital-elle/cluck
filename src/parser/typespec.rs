//! Parse CLU type specifications.

use crate::lex::{Token, TokenStream};
use crate::parser::ast::TypeSpec;
use crate::parser::ParseError;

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
