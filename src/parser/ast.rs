/// The Abstract Syntax tree for the CLU language.  The CLU specification provides the eBNF for
// the language. These items are used to represent that structure in memory.

#[derive(Debug, Clone, PartialEq, Eq)]
/// A module is the top level structure of a CLU program.  It contains the various top-level
/// definitions that can be found in a CLU program, along with equates.
pub struct Module {
    pub component: TopLevelItem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// A top-level item is a definition that can be found at the top level of a CLU program.
/// This includes procedures, clusters, and iterators.
pub enum TopLevelItem {
    Procedure(Procedure),
    Placeholder, // Just a placeholder until we implement this more.
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// This represents a Procedure definition.  It has a name, and an option argument list and returns
/// list, along with its body.  This does not yet model type parameters or exceptions.
pub struct Procedure {
    pub name: String,
    pub arg_list: Vec<Decl>,
    pub returns: Vec<TypeSpec>,
}

/// A Decl is variable declaration phrase.  In CLU this may include 1 or more identifiers that map
/// to a single type.
/// Example:  first, last: string
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decl {
    pub names: Vec<String>,
    pub typ: TypeSpec,
}

/// The routine body is the body of a procedure or iterator.  For now, we only implement
/// statements, and do not yet include equates or own variables.
#[derive(Debug, Clone, PartialEq, Eq)]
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
}

/// The statement is a core building block of the language.  The types of statements will be built
/// up as the compiler is built
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    Return(Vec<Expression>),
}

/// Expressions are items that give a value at the end.  These are operations, or stand-alone
/// primaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expression {
    Primary(Primary),
}

/// Primaries, as defined in the spec, are the building-block expressions that have value on their
/// own. Examples of a primary is a literal, invocations, constructors, etc.  they are not
/// syntheses of multiple expressions,
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Primary {
    Nil,
    True,
    False,
    IntLiteral(i64),
}
