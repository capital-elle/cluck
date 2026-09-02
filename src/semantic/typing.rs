//! Rules for handling CLU types.

// This module is staged scaffolding for implicit casting (e.g. int → real); nothing
// calls it yet, but `sem_tree::Expression::Cast` and the analyzer's BinaryExp handling
// are its intended consumers. Remove this allow once casting is wired up.
#![allow(dead_code)]

use super::{
    error::SemanticError,
    sem_tree::{Expression, TypeSpec, TypedExpression},
};
/// Returns `true` if an expression of type `from` can be implicitly cast to type `to`.
pub fn can_cast(from: &TypeSpec, to: &TypeSpec) -> bool {
    match (from, to) {
        (TypeSpec::Int, TypeSpec::Real) => true,
        (TypeSpec::Real, TypeSpec::Int) => false,
        _ => false,
    }
}

/// Create a cast expression from an expression to a type.
pub fn cast_expression(
    exp: &TypedExpression,
    to: &TypeSpec,
) -> Result<TypedExpression, SemanticError> {
    if !can_cast(&exp.typ, to) {
        return Err(SemanticError::TypeMismatch(
            format!("{:?}", exp.typ),
            format!("{:?}", to),
        ));
    }
    Ok(TypedExpression {
        typ: to.clone(),
        exp: Expression::Cast {
            typ: to.clone(),
            exp: Box::new(exp.clone()),
        },
    })
}
