//! The semantic tree mirrors the parser AST while adding information needed for code generation.
//! That information cannot be computed during parsing because it requires a full-tree view.

use std::collections::HashSet;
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

/// One named field of a `record` or `struct` type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub typ: TypeSpec,
}

/// The fields of a `record` or `struct` type, stored in canonical lexicographic name order with
/// unique, non-empty field names (CLU §7.10, §7.11, Appendix II.9, II.10).
#[derive(Clone, PartialEq, Eq)]
pub struct Fields(Box<[Field]>);

impl Fields {
    /// Build a canonicalized field list, rejecting empty lists and duplicate field names in source
    /// order.
    pub fn new(mut fields: Vec<Field>) -> Result<Self, SemanticError> {
        if fields.is_empty() {
            return Err(SemanticError::InvalidState);
        }
        let mut seen = HashSet::with_capacity(fields.len());
        for field in &fields {
            if !seen.insert(field.name.as_str()) {
                return Err(SemanticError::DuplicateField(field.name.clone()));
            }
        }
        fields.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Self(fields.into_boxed_slice()))
    }

    /// Return the fields in canonical lexicographic name order.
    pub fn as_slice(&self) -> &[Field] {
        &self.0
    }

    /// Iterate over the fields in canonical lexicographic name order.
    pub fn iter(&self) -> std::slice::Iter<'_, Field> {
        self.0.iter()
    }
}

struct FieldName<'a>(&'a str);

impl fmt::Debug for FieldName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl fmt::Debug for Fields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(
                self.0
                    .iter()
                    .map(|field| (FieldName(&field.name), &field.typ)),
            )
            .finish()
    }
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
    Record(Box<Fields>),
    Struct(Box<Fields>),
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
            ast::TypeSpec::Record(fields) => TypeSpec::Record(Self::resolve_fields(fields, named)?),
            ast::TypeSpec::Struct(fields) => TypeSpec::Struct(Self::resolve_fields(fields, named)?),
            ast::TypeSpec::Named(name) => named(name)?,
        })
    }

    fn resolve_fields(
        specs: &[ast::FieldSpec],
        named: &impl Fn(&str) -> Result<TypeSpec, SemanticError>,
    ) -> Result<Box<Fields>, SemanticError> {
        if specs.is_empty() {
            return Err(SemanticError::InvalidState);
        }
        // Check all selector names in source order before resolving types so duplicate names
        // always take precedence and report the first repeat in source order.
        let total_fields: usize = specs.iter().map(|spec| spec.names.len()).sum();
        let mut seen = HashSet::with_capacity(total_fields);
        for spec in specs {
            if spec.names.is_empty() {
                return Err(SemanticError::InvalidState);
            }
            for name in &spec.names {
                if !seen.insert(name.as_str()) {
                    return Err(SemanticError::DuplicateField(name.clone()));
                }
            }
        }

        let mut fields = Vec::with_capacity(total_fields);
        for spec in specs {
            let typ = Self::resolve(&spec.typ, named)?;
            for name in &spec.names {
                fields.push(Field {
                    name: name.clone(),
                    typ: typ.clone(),
                });
            }
        }
        Fields::new(fields).map(Box::new)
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
    use super::{Body, Expression, Field, Fields, Primary, Statement, TypeSpec, TypedExpression};
    use crate::parser::ast;
    use crate::semantic::error::SemanticError;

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

    #[test]
    fn fields_enforce_non_empty_source_order_duplicates_and_canonical_order() {
        assert_eq!(size_of::<TypeSpec>(), 16);
        assert_eq!(Fields::new(vec![]), Err(SemanticError::InvalidState));
        assert_eq!(
            Fields::new(vec![
                Field {
                    name: "z".to_owned(),
                    typ: TypeSpec::Int,
                },
                Field {
                    name: "a".to_owned(),
                    typ: TypeSpec::Int,
                },
                Field {
                    name: "z".to_owned(),
                    typ: TypeSpec::Bool,
                },
                Field {
                    name: "a".to_owned(),
                    typ: TypeSpec::Bool,
                },
            ]),
            Err(SemanticError::DuplicateField("z".to_owned()))
        );

        let empty_spec = ast::TypeSpec::Record(vec![ast::FieldSpec {
            names: vec![],
            typ: ast::TypeSpec::Int,
        }]);
        assert_eq!(
            TypeSpec::resolve(&empty_spec, &|_| Err(SemanticError::InvalidState)),
            Err(SemanticError::InvalidState)
        );

        let a = Fields::new(vec![
            Field {
                name: "y".to_owned(),
                typ: TypeSpec::Bool,
            },
            Field {
                name: "x".to_owned(),
                typ: TypeSpec::Int,
            },
        ])
        .unwrap();
        let b = Fields::new(vec![
            Field {
                name: "x".to_owned(),
                typ: TypeSpec::Int,
            },
            Field {
                name: "y".to_owned(),
                typ: TypeSpec::Bool,
            },
        ])
        .unwrap();
        assert_eq!(a, b);
        assert_eq!(
            a.as_slice()
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>(),
            ["x", "y"]
        );
        assert_eq!(a.iter().count(), 2);
    }
}
