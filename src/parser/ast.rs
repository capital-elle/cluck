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
    pub equates: Vec<SpannedEquate>,
    pub components: Vec<SpannedTopLevelItem>,
}

/// A top-level item is a definition that can be found at the top level of a CLU program.
/// Currently, only procedure definitions are supported.
#[derive(Debug, Clone, PartialEq)]
pub enum TopLevelItem {
    Procedure(Procedure),
}

/// This represents a Procedure definition.  It has a name, an optional argument list and a return
/// list, along with its body.  This does not yet model type parameters or exceptions.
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
    /// A type named by an identifier rather than a reserved word, such as `stream`.
    Named(String),
}

/// The statement is a core building block of the language.  The types of statements will be built
/// up as the compiler is built
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Return(Vec<SpannedExpression>),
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
    While {
        condition: SpannedExpression,
        body: Body,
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

    /// Boolean operators always return a boolean value as opposed to mathematical operators that
    /// return the same type that they are passed.
    pub fn is_boolean(&self) -> bool {
        matches!(
            self,
            BinaryOp::Equals
                | BinaryOp::LessThan
                | BinaryOp::GreaterThan
                | BinaryOp::GreaterThanOrEqual
                | BinaryOp::LessThanOrEqual
                | BinaryOp::NotEquals
                | BinaryOp::NotGreaterThan
                | BinaryOp::NotGreaterThanOrEqual
                | BinaryOp::NotLessThan
                | BinaryOp::NotLessThanOrEqual
                | BinaryOp::And
                | BinaryOp::Or
                | BinaryOp::Cand
                | BinaryOp::Cor
        )
    }
    /// Get the name of the binary operator as a string.  This is useful for generating code.
    /// However, code may not use these strings.
    pub fn to_name(&self) -> &'static str {
        match self {
            BinaryOp::Add => "add",
            BinaryOp::Sub => "sub",
            BinaryOp::Concat => "concat",
            BinaryOp::Mul => "mul",
            BinaryOp::Div => "div",
            BinaryOp::Remainder => "remainder",
            BinaryOp::Pow => "pow",
            BinaryOp::Equals => "equals",
            BinaryOp::NotEquals => "not_equals",
            BinaryOp::LessThan => "less_than",
            BinaryOp::GreaterThan => "greater_than",
            BinaryOp::LessThanOrEqual => "less_than_eq",
            BinaryOp::GreaterThanOrEqual => "greater_than_eq",
            BinaryOp::NotLessThan => "not_lt",
            BinaryOp::NotGreaterThan => "not_gt",
            BinaryOp::NotLessThanOrEqual => "not_gte",
            BinaryOp::NotGreaterThanOrEqual => "not_lte",
            BinaryOp::And => "and",
            BinaryOp::Or => "or",
            BinaryOp::Cand => "cand",
            BinaryOp::Cor => "cor",
        }
    }
}

/// An equate binds a name to a constant: a type, such as `ai = array[int]`, or a constant
/// expression, such as `limit = 10`.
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
    Invocation {
        target: Box<Primary>,
        args: Vec<SpannedExpression>,
    },
    /// `target[index]`: selects an element of a primary.
    Index {
        target: Box<Primary>,
        index: Box<SpannedExpression>,
    },
    ArrayConstructor {
        typ: TypeSpec,
        low_bound: Option<Box<SpannedExpression>>,
        vals: Vec<SpannedExpression>,
    },
    /// `typ$name[parameters]`: names an operation of a type, such as `int$add`.
    TypeOperation {
        typ: TypeSpec,
        name: String,
        parameters: Vec<Constant>,
    },
}

/// A type spec or a constant expression (CLU §8.3), such as an equate's value or an actual
/// parameter like `int` in `sort[int]`.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Expression(SpannedExpression),
    Type(TypeSpec),
    /// A lone, unparenthesized name, which may name either a type or a constant.
    Name(Spanned<String>),
}
