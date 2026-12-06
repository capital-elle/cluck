//! The semantic tree mirrors the parser AST while adding information needed for code generation.
//! That information cannot be computed during parsing because it requires a full-tree view.

use std::fmt;

use super::builtins::ResolvedOp;
use super::error::SemanticError;
use crate::lex::{CluChar, CluString};
use crate::parser::ast;

/// A module is the top-level structure of a CLU program. Equates are substituted during semantic
/// analysis, so a module holds only its routines and prototypes for the external procedures they
/// call.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub components: Vec<TopLevelItem>,
    pub external_prototypes: Vec<Prototype>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prototype {
    pub name: String,
    pub args: Vec<TypeSpec>,
    pub returns: Vec<TypeSpec>,
}

/// A top-level definition in a CLU module.
#[derive(Debug, Clone, PartialEq)]
pub enum TopLevelItem {
    Procedure(Procedure),
}

/// This represents a Procedure definition. It has a name, an optional argument list and a return
/// list, along with its body. This does not yet model type parameters or exceptions.
#[derive(Debug, Clone, PartialEq)]
pub struct Procedure {
    pub name: String,
    pub arg_list: Vec<Decl>,
    pub returns: Vec<TypeSpec>,
    pub body: RoutineBody,
}

/// A Decl is variable declaration phrase.  In CLU this may include 1 or more identifiers that map
/// to a single type.
/// Example:  first, last: string
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decl {
    pub names: Vec<String>,
    pub typ: TypeSpec,
}

impl Decl {
    /// Expands the declaration into each name paired with its shared type.
    pub fn params(&self) -> impl Iterator<Item = (&String, &TypeSpec)> {
        self.names.iter().map(move |name| (name, &self.typ))
    }
}

/// The routine body is the body of a procedure or iterator. Equates are substituted during
/// semantic analysis, so only own variables and statements remain.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutineBody {
    pub own_vars: Vec<OwnVar>,
    pub statements: Vec<Statement>,
}

/// One `own` declaration (CLU §13.5). Its variables keep their values from one call of the
/// routine to the next.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnVar {
    pub vars: Vec<(String, TypeSpec)>,
    /// The `Assign`, `MultiAssignInvocation` or `MultiAssignBuiltinCall` that stores the initial
    /// values in `vars`, if the declaration has any.
    pub init: Option<Statement>,
}

/// The Typespec is simply the specification of the type of a variable/argument.  It can be one of
/// CLU's built-in types, or a user defined one (i.e. a cluster)
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeSpec {
    Null,
    Bool,
    Int,
    Real,
    Char,
    String,
    Array(Box<TypeSpec>),
    /// The library's text stream type (Appendix III).
    Stream,
}

impl fmt::Display for TypeSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl TypeSpec {
    /// Convert a parser type, which may name types, into the semantic tree's own copy.
    /// `named` resolves each name in the scope the type spec appears in.
    pub(super) fn resolve(
        typ: &ast::TypeSpec,
        named: &impl Fn(&str) -> Result<TypeSpec, SemanticError>,
    ) -> Result<Self, SemanticError> {
        Ok(match typ {
            ast::TypeSpec::Null => TypeSpec::Null,
            ast::TypeSpec::Bool => TypeSpec::Bool,
            ast::TypeSpec::Int => TypeSpec::Int,
            ast::TypeSpec::Real => TypeSpec::Real,
            ast::TypeSpec::Char => TypeSpec::Char,
            ast::TypeSpec::String => TypeSpec::String,
            ast::TypeSpec::Array(inner) => TypeSpec::Array(Box::new(Self::resolve(inner, named)?)),
            ast::TypeSpec::Record(_) => {
                return Err(SemanticError::Unsupported("record types".to_owned()))
            }
            ast::TypeSpec::Struct(_) => {
                return Err(SemanticError::Unsupported("struct types".to_owned()))
            }
            ast::TypeSpec::Named(name) => named(name)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Return(Vec<TypedExpression>),
    InitializeVariable {
        name: String,
        typ: TypeSpec,
        exp: TypedExpression,
    },
    Decl {
        vars: Vec<String>,
        typ: TypeSpec,
    },
    Assign {
        name: String,
        exp: TypedExpression,
    },
    /// `idn, ... := exp, ...`: assigns each expression to the corresponding variable.
    MultiAssign {
        names: Vec<String>,
        exps: Vec<TypedExpression>,
    },
    /// `idn, ... := invocation`: assigns the results of a procedure invocation to variables.
    MultiAssignInvocation {
        names: Vec<String>,
        target: Primary,
        args: Vec<TypedExpression>,
    },
    /// `idn, ... := type$op(...)`: assigns the results of a built-in operation to variables.
    MultiAssignBuiltinCall {
        names: Vec<String>,
        op: ResolvedOp,
        args: Vec<TypedExpression>,
    },
    /// `decl, ... := invocation`: declares `vars` in order, then runs `assign`, the
    /// `MultiAssignInvocation` or `MultiAssignBuiltinCall` that stores the results in them.
    DeclInit {
        vars: Vec<(String, TypeSpec)>,
        assign: Box<Statement>,
    },
    If {
        condition: TypedExpression,
        then: Body,
        else_: Option<Body>,
    },
    While {
        condition: TypedExpression,
        body: Body,
    },
    Break,
    Continue,
    /// `begin <body> end`. The body's declarations are local to the block.
    Block(Body),
    Invocation {
        target: Primary,
        args: Vec<TypedExpression>,
    },
    /// A call to a built-in operation as a statement. Its results, if any, are discarded.
    BuiltinCall {
        op: ResolvedOp,
        args: Vec<TypedExpression>,
    },
}

/// A sequence of statements inside a block or control-flow branch.
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub statements: Vec<Statement>,
}

/// Typed expressions are expressions that have a type associated with them.  This is extra information that is
/// computed during the semantic analysis phase.
#[derive(Debug, Clone, PartialEq)]
pub struct TypedExpression {
    pub typ: TypeSpec,
    pub exp: Expression,
}

/// Expressions are items that give a value at the end.  These are operations, or stand-alone
/// primaries.
#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    Primary(Primary),
    /// Prefix operator (`-`, `~`). For analyzed trees, desugaring replaces this with a built-in
    /// call, so it does not reach code generation.
    UnaryExp {
        op: ast::UnaryOp,
        exp: Box<TypedExpression>,
    },
    /// Infix operator. For analyzed trees, desugaring replaces every operator except `cand` and
    /// `cor` with built-in calls; only `cand` and `cor` reach code generation.
    BinaryExp {
        op: ast::BinaryOp,
        left: Box<TypedExpression>,
        right: Box<TypedExpression>,
    },
}

/// Primaries, as defined in the spec, are the building-block expressions that have value on their
/// own. Examples of a primary is a literal, invocations, constructors, etc.  they are not
/// syntheses of multiple expressions,
#[derive(Debug, Clone, PartialEq)]
pub enum Primary {
    Nil,
    BoolLiteral(bool),
    IntLiteral(i64),
    RealLiteral(f64),
    CharLiteral(CluChar),
    StringLiteral(CluString),
    Identifier(String),
    Invocation {
        target: Box<Primary>,
        args: Vec<TypedExpression>,
    },
    /// A call to a built-in operation from the operation table.
    BuiltinCall {
        op: ResolvedOp,
        args: Vec<TypedExpression>,
    },
    /// A two-argument built-in operation applied repeatedly, equivalent to the nested calls
    /// `op(op(first, rest[0]), rest[1])` and evaluated in the same order. It is kept flat
    /// because long chains would otherwise make the tree as deep as the chain, and every
    /// recursive pass over the tree, including dropping it, could overflow the stack. Introduced
    /// only by desugaring.
    ChainedCall {
        op: ResolvedOp,
        first: Box<TypedExpression>,
        rest: Vec<TypedExpression>,
    },
    /// `array[elem_type]$[low_bound: vals]`. Desugaring replaces this with built-in calls, so it
    /// never reaches code generation.
    ArrayConstructor {
        elem_type: TypeSpec,
        low_bound: Option<Box<TypedExpression>>,
        vals: Vec<TypedExpression>,
    },
}

// Implementations for the AST nodes
impl Statement {
    /// Returns `true` if this statement always ends its basic block, so nothing after it in the
    /// same body runs. `break` and `continue` count: they leave the block, though not the routine.
    pub fn terminates(&self) -> bool {
        match self {
            Statement::Return(_) | Statement::Break | Statement::Continue => true,
            Statement::If { then, else_, .. } => {
                // An if statement terminates only if both branches exist and both terminate
                then.terminates() && else_.as_ref().is_some_and(|e| e.terminates())
            }
            // A block runs its body inline, so it terminates whenever its body does.
            Statement::Block(body) => body.terminates(),
            _ => false,
        }
    }
}

impl Body {
    pub fn terminates(&self) -> bool {
        self.statements.iter().any(|s| s.terminates())
    }
}

#[cfg(test)]
mod tests {
    use super::{Body, Expression, Primary, Statement, TypeSpec, TypedExpression};

    fn block(statements: Vec<Statement>) -> Statement {
        Statement::Block(Body { statements })
    }

    #[test]
    fn block_terminates_only_when_its_body_does() {
        assert!(!block(vec![]).terminates());
        assert!(!block(vec![Statement::Decl {
            vars: vec!["x".to_owned()],
            typ: TypeSpec::Int,
        }])
        .terminates());
        assert!(block(vec![Statement::Return(vec![])]).terminates());
        assert!(block(vec![Statement::Break]).terminates());
        assert!(block(vec![Statement::Continue]).terminates());
        assert!(block(vec![block(vec![block(vec![Statement::Return(vec![])])])]).terminates());
        assert!(!block(vec![block(vec![block(vec![])])]).terminates());
    }

    fn condition() -> TypedExpression {
        TypedExpression {
            typ: TypeSpec::Bool,
            exp: Expression::Primary(Primary::BoolLiteral(true)),
        }
    }

    fn returning_block() -> Body {
        Body {
            statements: vec![block(vec![Statement::Return(vec![])])],
        }
    }

    #[test]
    fn block_termination_composes_with_if_and_while() {
        let both_branches = Statement::If {
            condition: condition(),
            then: returning_block(),
            else_: Some(returning_block()),
        };
        assert!(both_branches.terminates());
        assert!(block(vec![both_branches]).terminates());

        let no_else = Statement::If {
            condition: condition(),
            then: returning_block(),
            else_: None,
        };
        assert!(!no_else.terminates());
        assert!(!block(vec![no_else]).terminates());

        // `break` ends the loop body, not the block that contains the loop.
        let loop_with_break = Statement::While {
            condition: condition(),
            body: Body {
                statements: vec![block(vec![Statement::Break])],
            },
        };
        assert!(!block(vec![loop_with_break]).terminates());
    }
}
