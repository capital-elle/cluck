/// The Abstract Syntax tree for the CLU language.  The CLU specification provides the eBNF for
// the language. These items are used to represent that structure in memory.
use crate::lex::Token;

#[derive(Debug, Clone, PartialEq)]
/// A module is the top level structure of a CLU program.  It contains the various top-level
/// definitions that can be found in a CLU program, along with equates.
pub struct Module {
    pub component: Vec<TopLevelItem>,
}

#[derive(Debug, Clone, PartialEq)]
/// A top-level item is a definition that can be found at the top level of a CLU program.
/// This includes procedures, clusters, and iterators.
pub enum TopLevelItem {
    Procedure(Procedure),
}

#[derive(Debug, Clone, PartialEq)]
/// This represents a Procedure definition.  It has a name, and an option argument list and returns
/// list, along with its body.  This does not yet model type parameters or exceptions.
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
    pub fn expand(&self) -> Vec<TypeSpec> {
        vec![self.typ.clone(); self.names.len()]
    }
}

/// The routine body is the body of a procedure or iterator.  For now, we only implement
/// statements, and do not yet include equates or own variables.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutineBody {
    pub statements: Vec<Statement>,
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
}

/// The statement is a core building block of the language.  The types of statements will be built
/// up as the compiler is built
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Return(Vec<Expression>),
    InitializeVariable {
        name: String,
        typ: TypeSpec,
        exp: Expression,
    },
    Decl {
        vars: Vec<String>,
        typ: TypeSpec,
    },
    If {
        condition: Expression,
        then: Body,
        else_: Option<Body>,
    },
    Assign {
        name: String,
        exp: Expression,
    },
    Invocation {
        target: Primary,
        args: Vec<Expression>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// The unary operator is an operator that takes a single operand.  In CLU, this is the negation or not operator.
pub enum UnaryOp {
    Negate,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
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
    pub fn from_token(token: &Token) -> Option<BinaryOp> {
        match token {
            Token::Plus => Some(BinaryOp::Add),
            Token::Minus => Some(BinaryOp::Sub),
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
    pub fn to_name(&self) -> String {
        match self {
            BinaryOp::Add => "add".to_owned(),
            BinaryOp::Sub => "sub".to_owned(),
            BinaryOp::Mul => "mul".to_owned(),
            BinaryOp::Div => "div".to_owned(),
            BinaryOp::Remainder => "remainder".to_owned(),
            BinaryOp::Pow => "pow".to_owned(),
            BinaryOp::Equals => "equals".to_owned(),
            BinaryOp::NotEquals => "not_equals".to_owned(),
            BinaryOp::LessThan => "less_than".to_owned(),
            BinaryOp::GreaterThan => "greater_than".to_owned(),
            BinaryOp::LessThanOrEqual => "less_than_eq".to_owned(),
            BinaryOp::GreaterThanOrEqual => "greater_than_eq".to_owned(),
            BinaryOp::NotLessThan => "not_lt".to_owned(),
            BinaryOp::NotGreaterThan => "not_gt".to_owned(),
            BinaryOp::NotLessThanOrEqual => "not_gte".to_owned(),
            BinaryOp::NotGreaterThanOrEqual => "not_lte".to_owned(),
            BinaryOp::And => "and".to_owned(),
            BinaryOp::Or => "or".to_owned(),
            BinaryOp::Cand => "cand".to_owned(),
            BinaryOp::Cor => "cor".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub statements: Vec<Statement>,
}

/// Expressions are items that give a value at the end.  These are operations, or stand-alone
/// primaries.
#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    Primary(Primary),
    UnaryExp {
        op: UnaryOp,
        exp: Box<Expression>,
    },
    BinaryExp {
        op: BinaryOp,
        left: Box<Expression>,
        right: Box<Expression>,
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
    CharLiteral(char),
    StringLiteral(String),
    Identifier(String),
    Invocation {
        target: Box<Primary>,
        args: Vec<Expression>,
    },
    ArrayConstructor {
        typ: TypeSpec,
        low_bound: Option<Box<Expression>>,
        vals: Vec<Expression>,
    },
}
