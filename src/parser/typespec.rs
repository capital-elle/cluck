/// Handle the various types that are in CLU.
use crate::lex::{Token, TokenStream};
use crate::parser::ast::TypeSpec;
use crate::parser::ParseError;

use super::map_ts_error;

pub fn parse_typespec(ts: &mut TokenStream) -> Result<TypeSpec, ParseError> {
    let tok = ts.advance().ok_or(ParseError::UnexpectedEOF)?.clone();
    match tok {
        Token::Int => Ok(TypeSpec::Int),
        Token::Real => Ok(TypeSpec::Real),
        Token::Bool => Ok(TypeSpec::Bool),
        Token::Null => Ok(TypeSpec::Null),
        Token::Char => Ok(TypeSpec::Char),
        Token::String => Ok(TypeSpec::String),
        Token::Array => {
            ts.expect_next(&Token::LBracket).map_err(map_ts_error)?;
            let typ = parse_typespec(ts)?;
            ts.expect_next(&Token::RBracket).map_err(map_ts_error)?;
            Ok(TypeSpec::Array(Box::new(typ)))
        }
        _ => Err(ParseError::UnexpectedToken {
            got: tok,
            want: "type specifier".to_owned(),
        }),
    }
}
