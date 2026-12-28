//! Define and format errors reported during semantic analysis.

use crate::lex::SourceSpan;
use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub enum SemanticError {
    Located {
        error: Box<SemanticError>,
        span: SourceSpan,
    },
    UndefinedSymbol(String),
    DuplicateSymbol(String),
    MissingParameters(String),
    InvalidActuals(String),
    SignatureConstant(String),
    InvalidParameterType(String),
    ParameterOperand(String),
    DuplicateField(String),
    DuplicateTag(String),
    /// A `tagcase` arm names a tag that the subject's type doesn't have (§11.6).
    UnknownTag {
        typ: String,
        name: String,
    },
    /// A `tagcase` has no arm for one of its subject type's tags (§11.6).
    MissingTag {
        typ: String,
        name: String,
    },
    /// A `tagcase` has an `others` arm although its arms name every tag of this type (§11.6).
    UnreachableOthers(String),
    /// The subject of a `tagcase` is not a oneof or variant (§11.6).
    NotATaggedUnion(String),
    /// A signals clause lists the same exception name twice (§13.1).
    DuplicateException(String),
    /// A signals clause lists `failure`, which every routine can signal without listing (§13.1).
    FailureInSignals,
    /// Two `when` handlers of one `except` statement (or one handler's name list) name the same
    /// exception (§12.2).
    DuplicateHandler(String),
    /// A `resignal` clause lists the same exception name more than once (§12.3).
    DuplicateResignal(String),
    /// An `exit` has no enclosing explicit `when` handler for that name, or its closest handler
    /// is `others`, `resignal`, or `(*)` (§12.4).
    ExitNotHandled(String),
    /// A `when` handler's declared variables do not match the values carried by an exception it
    /// catches (§12.2).
    HandlerTypeMismatch {
        name: String,
        expected: String,
        got: String,
    },
    TypeMismatch(String, String),
    /// A `return` statement gives a different number of values than the routine's `returns`
    /// clause declares.
    ReturnCountMismatch {
        expected: usize,
        got: usize,
    },
    /// A `yield` statement appears outside an iterator (§11.8).
    YieldOutsideIterator,
    /// A `yield` statement gives a different number of values than the iterator's `yields`
    /// clause declares (§11.8).
    YieldCountMismatch {
        expected: usize,
        got: usize,
    },
    /// A `signal` names an exception that is neither in the routine's signals clause nor
    /// `failure` (§12.1).
    UndeclaredSignal(String),
    /// A `signal` gives a different number of values than its exception carries (§12.1).
    SignalCountMismatch {
        name: String,
        expected: usize,
        got: usize,
    },
    /// A multiple assignment has a different number of target variables than right-hand values.
    AssignmentCountMismatch {
        expected: usize,
        got: usize,
    },
    /// A variable appears more than once on the left-hand side of a multiple assignment.
    DuplicateAssignmentTarget(String),
    /// A call used as an expression names a routine that doesn't return exactly one value.
    CallNotSingleValued {
        name: String,
        results: usize,
    },
    /// `typ$name` names an operation that the type doesn't have.
    UnknownOperation {
        typ: String,
        name: String,
    },
    /// A record or struct constructor, field selection, or field update names a field that the
    /// type doesn't have.
    UnknownField {
        typ: String,
        name: String,
    },
    /// A record or struct constructor omits a field required by the type.
    MissingField {
        typ: String,
        name: String,
    },
    OperationTakesNoParameters {
        typ: String,
        name: String,
    },
    /// A cluster's `is` list names an operation that none of its routines defines (CLU §13.3).
    OperationNotDefined(String),
    /// A call passes a different number of arguments than the routine takes.
    ArgumentCountMismatch {
        name: String,
        expected: usize,
        got: usize,
    },
    /// Syntax that parses but isn't handled by semantic analysis yet.
    Unsupported(String),
    /// A `break` or `continue` that is not inside a loop.
    OutsideLoop(String),
    /// An assignment to a name that an equate binds.
    AssignToConstant(String),
    /// An equate's value uses something that isn't a constant, such as a variable or a call.
    NonConstantEquate(String),
    /// An equate's value depends on itself.
    CyclicEquate(String),
    /// Evaluating an equate's value would signal, or gives a value that isn't representable.
    ConstantEvaluation(String),
    /// A constant exceeds the compiler's expansion or nesting limit.
    ConstantLimit(String),
    /// A real literal exceeds `Real_Max`.
    RealLiteralOverflow,
    /// A nonzero real literal is smaller in magnitude than `Real_Min`.
    RealLiteralUnderflow,
    /// An invocation names something that isn't a procedure, such as a variable or an equate.
    NotCallable(String),
    NotProcedureType(String),
    /// An iterator was invoked outside a `for` statement (§13.2).
    IteratorCall(String),
    NotAnIterator(String),
    ForVariableCountMismatch {
        expected: usize,
        got: usize,
    },
    /// A type spec names something that isn't a type, such as a variable or a constant equate.
    NotAType(String),
    /// An expression names a type equate, which has no value.
    NotAValue(String),
    TypeSetAsValue(String),
    /// A sequence constructor gives a low bound, which only array constructors take.
    SequenceLowBound,
    /// `rep` is used outside a cluster (CLU §13.3).
    RepOutsideCluster,
    /// `cvt` is used other than as a whole argument, result or exception value type of a
    /// cluster's routine (CLU §13.3).
    MisplacedCvt,
    /// `up` or `down` is used outside a cluster's routine (CLU §10.10).
    ConversionOutsideClusterRoutine(&'static str),
    InvalidState,
}

impl fmt::Display for SemanticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SemanticError::Located { error, span } => write!(f, "{error} at {span}"),
            SemanticError::UndefinedSymbol(name) => write!(f, "undefined symbol '{name}'"),
            SemanticError::SignatureConstant(name) => {
                write!(f, "unresolved signature constant '{name}'")
            }
            SemanticError::InvalidActuals(message) => f.write_str(message),
            SemanticError::MissingParameters(name) => write!(f, "'{name}' requires parameters"),
            SemanticError::ParameterOperand(name) => write!(
                f,
                "parameter '{name}' cannot be an operand in a constant expression"
            ),
            SemanticError::InvalidParameterType(typ) => write!(
                f,
                "invalid parameter type {typ}, expected type, int, real, bool, char, string or null"
            ),
            SemanticError::DuplicateSymbol(name) => write!(f, "duplicate symbol '{name}'"),
            SemanticError::DuplicateTag(name) => write!(f, "duplicate tag '{name}'"),
            SemanticError::UnknownTag { typ, name } => {
                write!(f, "type {typ} has no tag '{name}'")
            }
            SemanticError::MissingTag { typ, name } => {
                write!(f, "tagcase has no arm for tag '{name}' of type {typ}")
            }
            SemanticError::UnreachableOthers(typ) => {
                write!(
                    f,
                    "tagcase names every tag of type {typ}, so it cannot have an others arm"
                )
            }
            SemanticError::NotATaggedUnion(typ) => {
                write!(f, "tagcase needs a oneof or variant, but got type {typ}")
            }
            SemanticError::DuplicateField(name) => write!(f, "duplicate field '{name}'"),
            SemanticError::DuplicateException(name) => {
                write!(f, "duplicate exception '{name}' in signals clause")
            }
            SemanticError::FailureInSignals => {
                write!(
                    f,
                    "'failure' is implicit and can't be listed in a signals clause"
                )
            }
            SemanticError::DuplicateHandler(name) => {
                write!(f, "duplicate handler for '{name}'")
            }
            SemanticError::DuplicateResignal(name) => {
                write!(f, "'{name}' is listed more than once in resignal")
            }
            SemanticError::ExitNotHandled(name) => {
                write!(
                    f,
                    "exit '{name}' has no enclosing explicit 'when {name}' handler"
                )
            }
            SemanticError::HandlerTypeMismatch {
                name,
                expected,
                got,
            } => write!(
                f,
                "handler for '{name}' expects ({expected}) but '{name}' carries ({got})"
            ),
            SemanticError::TypeMismatch(got, want) => {
                write!(f, "type mismatch: expected {want}, got {got}")
            }
            SemanticError::ReturnCountMismatch { expected, got } => {
                write!(
                    f,
                    "wrong number of return values: expected {expected}, got {got}"
                )
            }
            SemanticError::YieldOutsideIterator => f.write_str("'yield' outside of an iterator"),
            SemanticError::YieldCountMismatch { expected, got } => {
                write!(
                    f,
                    "wrong number of yield values: expected {expected}, got {got}"
                )
            }
            SemanticError::UndeclaredSignal(name) => {
                write!(f, "'{name}' is not in the routine's signals clause")
            }
            SemanticError::SignalCountMismatch {
                name,
                expected,
                got,
            } => write!(
                f,
                "wrong number of values for signal '{name}': expected {expected}, got {got}"
            ),
            SemanticError::AssignmentCountMismatch { expected, got } => {
                write!(
                    f,
                    "wrong number of values in assignment: expected {expected}, got {got}"
                )
            }
            SemanticError::DuplicateAssignmentTarget(name) => {
                write!(f, "duplicate assignment target '{name}'")
            }
            SemanticError::CallNotSingleValued { name, results } => write!(
                f,
                "'{name}' returns {results} values, but a call used as an expression must return exactly one"
            ),
            SemanticError::UnknownOperation { typ, name } => {
                write!(f, "type {typ} has no operation '{name}'")
            }
            SemanticError::UnknownField { typ, name } => {
                write!(f, "type {typ} has no field '{name}'")
            }
            SemanticError::MissingField { typ, name } => {
                write!(f, "missing field '{name}' for type {typ}")
            }
            SemanticError::OperationTakesNoParameters { typ, name } => {
                write!(f, "operation '{typ}${name}' takes no parameters")
            }
            SemanticError::OperationNotDefined(name) => {
                write!(f, "no routine defines the operation '{name}'")
            }
            SemanticError::ArgumentCountMismatch {
                name,
                expected,
                got,
            } => write!(
                f,
                "'{name}' takes {expected} arguments, but was given {got}"
            ),
            SemanticError::Unsupported(what) => write!(f, "unsupported: {what}"),
            SemanticError::OutsideLoop(stmt) => write!(f, "'{stmt}' outside of a loop"),
            SemanticError::AssignToConstant(name) => {
                write!(f, "cannot assign to constant '{name}'")
            }
            SemanticError::NonConstantEquate(what) => {
                write!(f, "{what} cannot be used in a constant expression")
            }
            SemanticError::CyclicEquate(name) => write!(f, "equate '{name}' depends on itself"),
            SemanticError::ConstantEvaluation(what) | SemanticError::ConstantLimit(what) => {
                write!(f, "constant evaluation failed: {what}")
            }
            SemanticError::RealLiteralOverflow => write!(f, "real literal overflows"),
            SemanticError::RealLiteralUnderflow => write!(f, "real literal underflows"),
            SemanticError::NotProcedureType(typ) => write!(f, "cannot call a value of type {typ}"),
            SemanticError::NotCallable(name) => write!(f, "'{name}' is not a procedure"),
            SemanticError::NotAnIterator(name) => write!(f, "'{name}' is not an iterator"),
            SemanticError::ForVariableCountMismatch { expected, got } => write!(
                f,
                "wrong number of loop variables: expected {expected}, got {got}"
            ),
            SemanticError::IteratorCall(name) => {
                write!(
                    f,
                    "iterator '{name}' can only be invoked by a for statement"
                )
            }
            SemanticError::NotAType(name) => write!(f, "'{name}' is not a type"),
            SemanticError::TypeSetAsValue(name) => {
                write!(f, "type set '{name}' cannot be used as a value")
            }
            SemanticError::NotAValue(name) => write!(f, "'{name}' is a type, not a value"),
            SemanticError::SequenceLowBound => {
                f.write_str("a sequence constructor takes no low bound")
            }
            SemanticError::RepOutsideCluster => f.write_str("'rep' is only valid inside a cluster"),
            SemanticError::MisplacedCvt => f.write_str(
                "'cvt' is only valid as a whole argument, result or signal type of a cluster's \
                 routine",
            ),
            SemanticError::ConversionOutsideClusterRoutine(keyword) => {
                write!(f, "'{keyword}' is only valid in the routines of a cluster")
            }
            SemanticError::InvalidState => write!(f, "invalid compiler state"),
        }
    }
}

impl std::error::Error for SemanticError {}

impl SemanticError {
    pub(super) fn cause(&self) -> &Self {
        match self {
            Self::Located { error, .. } => error,
            other => other,
        }
    }

    /// Attach a source span to this error, unless it already has one.
    pub fn at(self, span: Option<SourceSpan>) -> Self {
        if matches!(self, SemanticError::Located { .. }) {
            return self;
        }
        match span {
            Some(span) => SemanticError::Located {
                error: Box::new(self),
                span,
            },
            None => self,
        }
    }
}
