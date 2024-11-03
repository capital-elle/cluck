/// Handle the various types that are in CLU.
use crate::lex::{Token, TokenStream};
use crate::parser::ast::TypeSpec;
use crate::parser::ParseError;

pub fn parse_typespec(ts: &mut TokenStream) -> Result<TypeSpec, ParseError> {
    let tok = ts.next().ok_or(ParseError::UnexpectedEOF)?;
    match tok {
        Token::Int => Ok(TypeSpec::Int),
        Token::Real => Ok(TypeSpec::Real),
        Token::Bool => Ok(TypeSpec::Bool),
        Token::Null => Ok(TypeSpec::Null),
        Token::Char => Ok(TypeSpec::Char),
        Token::String => Ok(TypeSpec::String),
        _ => Err(ParseError::UnexpectedToken {
            got: tok,
            want: "type specifier".to_owned(),
        }),
    }
}
