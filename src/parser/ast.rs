//! The Abstract Syntax tree for the CLU language.  The CLU specification provides the eBNF for
//! the language. These items are used to represent that structure in memory.
use crate::lex::{token::Precedence, CluChar, CluReal, CluString, SourceSpan, Token};
use std::fmt;

/// An AST node paired structurally with its optional source location.
///
/// Spans are diagnostic metadata: equality and debug tree output intentionally
/// operate on the node only.
#[derive(Clone)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Option<SourceSpan>,
}

impl<T> Spanned<T> {
    /// Create a new spanned node with an optional source location.
    pub fn new(node: T, span: Option<SourceSpan>) -> Self {
        Self { node, span }
    }
}

impl<T: fmt::Debug> fmt::Debug for Spanned<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.node.fmt(f)
    }
}

impl<T: PartialEq> PartialEq for Spanned<T> {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node
    }
}

impl<T: Eq> Eq for Spanned<T> {}

pub type SpannedEquate = Spanned<Equate>;
pub type SpannedExpression = Spanned<Expression>;
pub type SpannedStatement = Spanned<Statement>;
pub type SpannedTopLevelItem = Spanned<TopLevelItem>;

/// A module is the top level structure of a CLU program.  It contains the various top-level
/// definitions that can be found in a CLU program, along with equates.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    /// The equate groups of the file, in source order.
    pub equates: Vec<EquateGroup>,
    pub components: Vec<SpannedTopLevelItem>,
}

/// The equates before one of a file's definitions (CLU §13).
#[derive(Debug, Clone, PartialEq)]
pub struct EquateGroup {
    /// The index in `Module::components` of the definition that follows the group.
    pub before: usize,
    pub equates: Vec<SpannedEquate>,
}

/// A top-level item is a definition that can be found at the top level of a CLU program.
#[derive(Debug, Clone, PartialEq)]
pub enum TopLevelItem {
    Procedure(Procedure),
    Iterator(Iter),
    Cluster(Cluster),
}

impl TopLevelItem {
    pub fn name(&self) -> &str {
        match self {
            Self::Procedure(p) => &p.name,
            Self::Iterator(i) => &i.name,
            Self::Cluster(c) => &c.name,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub names: Vec<Spanned<String>>,
    pub kind: ParameterKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParameterKind {
    Type,
    Constant(TypeSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Restriction {
    pub parameter: Spanned<String>,
    pub kind: RestrictionKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RestrictionKind {
    Has(Vec<OperationDecl>),
    InNamed(Spanned<String>),
    InLiteral(TypeSet),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeSet {
    pub binder: Spanned<String>,
    pub declarations: Vec<OperationDecl>,
    pub equates: Vec<SpannedEquate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OperationDecl {
    pub operations: Vec<OperationName>,
    pub typ: TypeSpec,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OperationName {
    pub name: Spanned<String>,
    pub arguments: Vec<Spanned<Constant>>,
}

/// A cluster definition (CLU §13.3), which implements a new data type.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub restrictions: Vec<Restriction>,
    /// The names in the `is` list: the type's operations, in source order.
    pub operations: Vec<Spanned<String>>,
    /// The equates before and after `rep`. They form one group (§8.3), so where each one sat
    /// relative to `rep` isn't kept.
    pub equates: Vec<SpannedEquate>,
    pub rep: Spanned<TypeSpec>,
    /// Each own variable is held as the declaration that follows `own`, as in `RoutineBody`.
    pub own_vars: Vec<SpannedStatement>,
    pub routines: Vec<Spanned<Routine>>,
}

/// A routine inside a cluster: either a procedure or an iterator (CLU §13.3).
#[derive(Debug, Clone, PartialEq)]
pub enum Routine {
    Procedure(Procedure),
    Iterator(Iter),
}

impl Routine {
    pub fn name(&self) -> &str {
        match self {
            Routine::Procedure(procedure) => &procedure.name,
            Routine::Iterator(iterator) => &iterator.name,
        }
    }
}

/// This represents a Procedure definition.  It has a name, an optional argument list, a return
/// list and a signals list, along with its body.
#[derive(Debug, Clone, PartialEq)]
pub struct Procedure {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub restrictions: Vec<Restriction>,
    pub arg_list: Vec<Decl>,
    pub returns: Vec<TypeSpec>,
    pub signals: Vec<ExceptionSpec>,
    pub body: RoutineBody,
}

/// An iterator definition (CLU §13.2), with an optional `yields` clause in place of `returns`.
#[derive(Debug, Clone, PartialEq)]
pub struct Iter {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub restrictions: Vec<Restriction>,
    pub arg_list: Vec<Decl>,
    pub yields: Vec<TypeSpec>,
    pub signals: Vec<ExceptionSpec>,
    pub body: RoutineBody,
}

/// One `name [ ( type_spec, ... ) ]` entry in a signals clause, in source order.
#[derive(Debug, Clone, PartialEq)]
pub struct ExceptionSpec {
    pub name: String,
    pub types: Vec<TypeSpec>,
}

/// A Decl is variable declaration phrase.  In CLU this may include 1 or more identifiers that map
/// to a single type.
/// Example:  first, last: string
#[derive(Debug, Clone, PartialEq)]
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

/// The routine body is the body of a procedure or iterator: its equates, its own variables, and
/// its statements.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutineBody {
    pub equates: Vec<SpannedEquate>,
    /// Each own variable is held as the declaration that follows `own`: a `Decl`,
    /// `InitializeVariable` or `DeclInitInvocation` statement.
    pub own_vars: Vec<SpannedStatement>,
    pub statements: Vec<SpannedStatement>,
}

/// One `name, ... : type_spec` entry in a `record`, `struct`, `oneof`, or `variant` type spec.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldSpec {
    pub names: Vec<String>,
    pub typ: TypeSpec,
}

/// The Typespec is simply the specification of the type of a variable/argument.  It can be one of
/// CLU's built-in types, or a user defined one (i.e. a cluster)
#[derive(Debug, Clone, PartialEq)]
pub enum TypeSpec {
    Null,
    Bool,
    Int,
    Real,
    Char,
    String,
    Any,
    Procedure(Box<ProcedureType>),
    Iterator(Box<IteratorType>),
    Array(Box<TypeSpec>),
    Sequence(Box<TypeSpec>),
    Record(Vec<FieldSpec>),
    Oneof(Vec<FieldSpec>),
    Variant(Vec<FieldSpec>),
    Struct(Vec<FieldSpec>),
    /// A type named by an identifier rather than a reserved word, such as `stream`.
    Named(String),
    Instance(String, Vec<Spanned<Constant>>),
    /// `rep`, a cluster's representation type.
    Rep,
    /// `cvt`: the cluster's type outside a routine and `rep` inside it.
    Cvt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IteratorType {
    pub args: Vec<TypeSpec>,
    pub yields: Vec<TypeSpec>,
    pub signals: Vec<ExceptionSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcedureType {
    pub args: Vec<TypeSpec>,
    pub returns: Vec<TypeSpec>,
    pub signals: Vec<ExceptionSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ForBindings {
    Declarations(Vec<Decl>),
    Existing(Vec<String>),
}

/// The statement is a core building block of the language.  The types of statements will be built
/// up as the compiler is built
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Return(Vec<SpannedExpression>),
    Yield(Vec<SpannedExpression>),
    /// `signal name [ ( expression, ... ) ]` (CLU §12.1).
    Signal {
        name: String,
        values: Vec<SpannedExpression>,
    },
    /// `exit name [ ( expression, ... ) ]` (CLU §12.4).
    Exit {
        name: String,
        values: Vec<SpannedExpression>,
    },
    /// `statement except { when_handler } [ others_handler ] end` (CLU §12.2).
    Except {
        statement: Box<SpannedStatement>,
        handlers: Vec<Spanned<WhenHandler>>,
        others: Option<Spanned<OthersHandler>>,
    },
    /// `statement resignal name, ...` (CLU §12.3).
    Resignal {
        statement: Box<SpannedStatement>,
        names: Spanned<Vec<String>>,
    },
    InitializeVariable {
        name: String,
        typ: TypeSpec,
        exp: SpannedExpression,
    },
    Decl {
        vars: Vec<String>,
        typ: TypeSpec,
    },
    If {
        condition: SpannedExpression,
        then: Body,
        else_: Option<Body>,
    },
    For {
        bindings: ForBindings,
        call: Spanned<Primary>,
        body: Body,
    },
    While {
        condition: SpannedExpression,
        body: Body,
    },
    /// `tagcase expression tag_arm { tag_arm } [ others : body ] end` (CLU §11.6).
    TagCase {
        subject: SpannedExpression,
        arms: Vec<Spanned<TagArm>>,
        others: Option<Spanned<Body>>,
    },
    Break,
    Continue,
    /// `begin <body> end`: groups statements in a new scope.
    Block(Body),
    Assign {
        name: String,
        exp: SpannedExpression,
    },
    /// `primary[index] := value`: updates one element of a value.
    ElementUpdate {
        target: Primary,
        index: SpannedExpression,
        value: SpannedExpression,
    },
    /// `primary.name := value`: updates one component of a value (CLU §11.2.2).
    FieldUpdate {
        target: Primary,
        name: String,
        value: SpannedExpression,
    },
    /// `idn, ... := exp, ...`: assigns multiple expressions to variables.
    MultiAssign {
        names: Vec<String>,
        exps: Vec<SpannedExpression>,
    },
    /// `idn, ... := invocation`: assigns the results of an invocation to variables.
    MultiAssignInvocation {
        names: Vec<String>,
        target: Primary,
        args: Vec<SpannedExpression>,
    },
    /// `decl, ... := invocation`: declares variables and initializes them from the results of an
    /// invocation.
    DeclInitInvocation {
        decls: Vec<Decl>,
        target: Primary,
        args: Vec<SpannedExpression>,
    },
    Invocation {
        target: Primary,
        args: Vec<SpannedExpression>,
    },
}

/// One `tag name, ... [ ( idn : type_spec ) ] : body` arm of a `tagcase` statement (CLU §11.6).
#[derive(Debug, Clone, PartialEq)]
pub struct TagArm {
    pub tags: Vec<String>,
    pub binding: Option<(String, TypeSpec)>,
    pub body: Body,
}

/// Arguments accepted by a `when` handler: typed declarations, or `(*)` to discard any values
/// (CLU §12.2).
#[derive(Debug, Clone, PartialEq)]
pub enum HandlerArgs {
    Decls(Vec<Decl>),
    Ignored,
}

/// One `when name, ... [ ( decl, ... ) | (*) ] : body` branch of an `except` statement
/// (CLU §12.2).
#[derive(Debug, Clone, PartialEq)]
pub struct WhenHandler {
    pub names: Vec<String>,
    pub args: HandlerArgs,
    pub body: Body,
}

/// Optional `others [ ( idn : type_spec ) ] : body` branch of an `except` statement (CLU §12.2).
#[derive(Debug, Clone, PartialEq)]
pub struct OthersHandler {
    pub var: Option<(String, TypeSpec)>,
    pub body: Body,
}

/// The unary operator is an operator that takes a single operand.  In CLU, this is the negation or not operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Negate,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Concat,
    Mul,
    Div,
    Remainder,
    Pow,
    Equals,
    NotEquals,
    LessThan,
    GreaterThan,
    LessThanOrEqual,
    GreaterThanOrEqual,
    NotLessThan,
    NotGreaterThan,
    NotLessThanOrEqual,
    NotGreaterThanOrEqual,

    And,
    Cand,
    Or,
    Cor,
}

impl BinaryOp {
    /// Convert a token to its corresponding binary operator, if applicable.
    pub fn from_token(token: &Token) -> Option<BinaryOp> {
        match token {
            Token::Plus => Some(BinaryOp::Add),
            Token::Minus => Some(BinaryOp::Sub),
            Token::Concat => Some(BinaryOp::Concat),
            Token::Mul => Some(BinaryOp::Mul),
            Token::Div => Some(BinaryOp::Div),
            Token::Remainder => Some(BinaryOp::Remainder),
            Token::Power => Some(BinaryOp::Pow),
            Token::Equals => Some(BinaryOp::Equals),
            Token::NotEquals => Some(BinaryOp::NotEquals),
            Token::LessThan => Some(BinaryOp::LessThan),
            Token::GreaterThan => Some(BinaryOp::GreaterThan),
            Token::LessThanEqual => Some(BinaryOp::LessThanOrEqual),
            Token::GreaterThanEqual => Some(BinaryOp::GreaterThanOrEqual),
            Token::NotLessThan => Some(BinaryOp::NotLessThan),
            Token::NotGreaterThan => Some(BinaryOp::NotGreaterThan),
            Token::NotLessThanEqual => Some(BinaryOp::NotLessThanOrEqual),
            Token::NotGreaterThanEqual => Some(BinaryOp::NotGreaterThanOrEqual),
            Token::And => Some(BinaryOp::And),
            Token::Cand => Some(BinaryOp::Cand),
            Token::Or => Some(BinaryOp::Or),
            Token::Cor => Some(BinaryOp::Cor),
            _ => None,
        }
    }

    /// Return this operator's precedence level in the CLU expression grammar.
    pub(crate) fn precedence(self) -> Precedence {
        match self {
            BinaryOp::Pow => Precedence::Power,
            BinaryOp::Mul | BinaryOp::Div | BinaryOp::Remainder => Precedence::Multiplicative,
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Concat => Precedence::Additive,
            BinaryOp::Equals
            | BinaryOp::NotEquals
            | BinaryOp::LessThan
            | BinaryOp::GreaterThan
            | BinaryOp::LessThanOrEqual
            | BinaryOp::GreaterThanOrEqual
            | BinaryOp::NotLessThan
            | BinaryOp::NotGreaterThan
            | BinaryOp::NotLessThanOrEqual
            | BinaryOp::NotGreaterThanOrEqual => Precedence::Comparison,
            BinaryOp::And | BinaryOp::Cand => Precedence::Conjunction,
            BinaryOp::Or | BinaryOp::Cor => Precedence::Disjunction,
        }
    }
}

/// An equate binds a name to a type, a constant expression or a type set.
#[derive(Debug, Clone, PartialEq)]
pub struct Equate {
    pub name: String,
    pub value: Constant,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub equates: Vec<SpannedEquate>,
    pub statements: Vec<SpannedStatement>,
}

/// Expressions are items that give a value at the end.  These are operations, or stand-alone
/// primaries.
#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    Primary(Primary),
    UnaryExp {
        op: UnaryOp,
        exp: Box<SpannedExpression>,
    },
    BinaryExp {
        op: BinaryOp,
        left: Box<SpannedExpression>,
        right: Box<SpannedExpression>,
    },
}

/// One `name, ... : expression` entry in a record or struct constructor.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldInit {
    pub names: Vec<String>,
    pub value: SpannedExpression,
}

/// Primaries, as defined in the spec, are the building-block expressions that have value on their
/// own. Examples of a primary is a literal, invocations, constructors, etc.  they are not
/// syntheses of multiple expressions,
#[derive(Debug, Clone, PartialEq)]
pub enum Primary {
    Nil,
    BoolLiteral(bool),
    IntLiteral(i64),
    RealLiteral(CluReal),
    CharLiteral(CluChar),
    StringLiteral(CluString),
    Identifier(String),
    Instance(String, Vec<Spanned<Constant>>),
    Invocation {
        target: Box<Primary>,
        args: Vec<SpannedExpression>,
    },
    /// `target[index]`: selects an element of a primary.
    Index {
        target: Box<Primary>,
        index: Box<SpannedExpression>,
    },
    /// `target.name`: selects a component of a primary (CLU §10.5.2).
    FieldSelection {
        target: Box<Primary>,
        name: String,
    },
    ArrayConstructor {
        typ: TypeSpec,
        low_bound: Option<Box<SpannedExpression>>,
        vals: Vec<SpannedExpression>,
    },
    /// `typ${ name, ... : expr, ... }`: constructs a record or struct value.
    FieldConstructor {
        typ: TypeSpec,
        fields: Vec<FieldInit>,
    },
    /// `typ$name[parameters]`: names an operation of a type, such as `int$add`.
    TypeOperation {
        typ: TypeSpec,
        name: String,
        parameters: Vec<Spanned<Constant>>,
    },
    /// `up(e)`: views a value of a cluster's rep as the cluster's type (CLU §10.10).
    Up(Box<SpannedExpression>),
    /// `down(e)`: views a value of a cluster's type as its rep (CLU §10.10).
    Down(Box<SpannedExpression>),
    /// `force[type_spec]`: the procedure that gets a value of that type out of an `any` (CLU §10.11).
    Force(Box<TypeSpec>),
}

/// A type spec or a constant expression (CLU §8.3), such as an equate's value or an actual
/// parameter like `int` in `sort[int]`.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    /// An unparenthesized bracketed name may also denote a type.
    Bracketed(SpannedExpression),
    Expression(SpannedExpression),
    Type(TypeSpec),
    /// Only allowed on the right of an equate.
    TypeSet(Box<TypeSet>),
    /// A lone name can also alias a type set in an equate.
    Name(Spanned<String>),
}

impl Constant {
    pub fn index(&self) -> Option<std::borrow::Cow<'_, SpannedExpression>> {
        use std::borrow::Cow;
        match self {
            Self::Name(id) => Some(Cow::Owned(Spanned::new(
                Expression::Primary(Primary::Identifier(id.node.clone())),
                id.span,
            ))),
            Self::Expression(e) | Self::Bracketed(e) => Some(Cow::Borrowed(e)),
            Self::Type(_) | Self::TypeSet(_) => None,
        }
    }
}
