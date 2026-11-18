//! Parse CLU type specifications.

use crate::lex::{Token, TokenStream};
use crate::parser::ast::TypeSpec;
use crate::parser::ParseError;

/// Parse a CLU type specification: primitive types or array types.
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
        _ => Err(ParseError::ExpectedTypeSpecifier { got: tok }),
    };
    result.map_err(|error| error.at(span))
}
