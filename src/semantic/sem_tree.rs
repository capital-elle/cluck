//! The semantic tree mirrors the parser AST while adding information needed for code generation.
//! That information cannot be computed during parsing because it requires a full-tree view.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::sync::Arc;

use super::analyzer::Outputs;
use super::builtins::ResolvedOp;
use super::error::SemanticError;
use super::instance::{Actual, ClusterType, Instance};
use crate::lex::{CluChar, CluString};
use crate::parser::ast;

/// A module is the top-level structure of a CLU program. Equates are substituted during semantic
/// analysis, so a module holds only its routines and prototypes for the external routines they
/// call.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub components: Vec<TopLevelItem>,
    pub external_prototypes: Vec<Prototype>,
}

/// Both targets use the native CLU calling convention. Only compiled routines
/// export a procedure value record from their defining module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkTarget {
    Compiled,
    Runtime(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prototype {
    /// The lookup key from `Callee::key`.
    pub name: String,
    pub target: LinkTarget,
    pub args: Vec<TypeSpec>,
    pub outputs: Outputs,
    /// Sorted by name.
    pub signals: Vec<ExceptionSpec>,
}

pub(super) fn check_signal_name<'a>(
    names: &mut HashSet<&'a str>,
    name: &'a str,
) -> Result<(), SemanticError> {
    if name == "failure" {
        return Err(SemanticError::FailureInSignals);
    }
    if !names.insert(name) {
        return Err(SemanticError::DuplicateException(name.to_owned()));
    }
    Ok(())
}

/// One exception a routine can signal, with the types of the values it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionSpec {
    pub name: String,
    pub types: Vec<TypeSpec>,
}

/// A top-level definition in a CLU module.
#[derive(Debug, Clone, PartialEq)]
pub enum TopLevelItem {
    Procedure(Procedure),
    Iterator(Iter),
    Cluster(Cluster),
}

impl TopLevelItem {
    /// The procedures this item defines: a procedure itself, or each procedure among a
    /// cluster's routines.
    pub fn procedures(&self) -> impl Iterator<Item = &Procedure> {
        let (single, routines) = match self {
            TopLevelItem::Procedure(procedure) => (Some(procedure), [].as_slice()),
            TopLevelItem::Iterator(_) => (None, [].as_slice()),
            TopLevelItem::Cluster(cluster) => (None, cluster.routines.as_slice()),
        };
        single
            .into_iter()
            .chain(routines.iter().filter_map(|routine| match routine {
                Routine::Procedure(procedure) => Some(procedure),
                Routine::Iterator(_) => None,
            }))
    }
}

/// A cluster (CLU §13.3). Its rep and equates are substituted during semantic analysis, so only
/// its own variables and its routines remain, each routine named `cluster$routine`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    pub name: String,
    pub operations: BTreeSet<String>,
    /// Shared by every routine of the cluster, and initialized on the first call of any of them,
    /// before that routine's own variables (CLU §13.5).
    pub own_vars: Vec<OwnVar>,
    pub routines: Vec<Routine>,
}

/// A routine defined by a cluster: a procedure or an iterator.
#[derive(Debug, Clone, PartialEq)]
pub enum Routine {
    Procedure(Procedure),
    Iterator(Iter),
}

/// This represents a Procedure definition. It has a name, an optional argument list, a return
/// list and the exceptions it signals, along with its body.
#[derive(Debug, Clone, PartialEq)]
pub struct Procedure {
    pub name: String,
    pub parameters: super::requirements::Parameters,
    pub arg_list: Vec<Decl>,
    pub returns: Vec<TypeSpec>,
    /// Sorted by name.
    pub signals: Vec<ExceptionSpec>,
    pub body: RoutineBody,
}

/// An iterator definition (CLU §13.2). It has a name, an optional argument list, a yields list,
/// the exceptions it signals, and a body.
#[derive(Debug, Clone, PartialEq)]
pub struct Iter {
    pub name: String,
    pub parameters: super::requirements::Parameters,
    pub arg_list: Vec<Decl>,
    pub yields: Vec<TypeSpec>,
    /// Sorted by name.
    pub signals: Vec<ExceptionSpec>,
    pub body: RoutineBody,
}

/// A Decl is variable declaration phrase.  In CLU this may include 1 or more identifiers that map
/// to a single type.
/// Example:  first, last: string
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decl {
    pub names: Vec<String>,
    pub typ: TypeSpec,
    /// For a formal declared `cvt` (CLU §13.3), the cluster's type, which callers pass. `typ` is
    /// then the cluster's rep, the type the routine's body sees.
    pub abstract_typ: Option<TypeSpec>,
}

impl Decl {
    /// Expands the declaration into each name paired with its shared type.
    pub fn params(&self) -> impl Iterator<Item = (&String, &TypeSpec)> {
        self.names.iter().map(move |name| (name, &self.typ))
    }

    /// The type callers pass for each formal this declares.
    pub fn outside_typ(&self) -> &TypeSpec {
        self.abstract_typ.as_ref().unwrap_or(&self.typ)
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
#[derive(Clone, Eq)]
pub struct Fields(pub(super) Box<[Field]>);

impl Fields {
    /// Build a canonicalized field list, rejecting empty lists and duplicate field names in source
    /// order.
    pub fn new(mut fields: Vec<Field>) -> Result<Self, SemanticError> {
        if fields.is_empty() {
            return Err(SemanticError::InvalidState);
        }
        let mut seen = HashSet::with_capacity(fields.len());
        for field in &fields {
            if field.name.is_empty() {
                return Err(SemanticError::InvalidState);
            }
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

    /// Return the canonical index of `name`, if this field list contains it.
    pub fn position(&self, name: &str) -> Option<usize> {
        self.0
            .binary_search_by(|field| field.name.as_str().cmp(name))
            .ok()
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

impl PartialEq for Fields {
    fn eq(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        if self.0.len() != other.0.len() {
            return false;
        }
        let mut worklist = Vec::with_capacity(self.0.len());
        push_field_pairs(&self.0, &other.0, &mut worklist) && types_eq_worklist(worklist)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutineType {
    pub args: Vec<TypeSpec>,
    pub results: Vec<TypeSpec>,
    /// Sorted by name, as in the routine calling convention.
    pub signals: Vec<ExceptionSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormalId {
    pub owner: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parameter {
    Type(Arc<FormalId>),
    Constant(Arc<FormalId>, TypeSpec),
}

/// The Typespec is simply the specification of the type of a variable/argument.  It can be one of
/// CLU's built-in types, or a user defined one (i.e. a cluster)
#[derive(Debug, Clone, Eq)]
pub enum TypeSpec {
    Parameter(Arc<FormalId>),
    Null,
    Bool,
    Int,
    Real,
    Char,
    String,
    /// The union of all types (CLU §7.7). Its values are boxes that record the object's own type.
    Any,
    Procedure(Arc<RoutineType>),
    Iterator(Arc<RoutineType>),
    Array(Arc<TypeSpec>),
    Sequence(Arc<TypeSpec>),
    Record(Arc<Fields>),
    Oneof(Arc<Fields>),
    Variant(Arc<Fields>),
    Struct(Arc<Fields>),
    Date,
    FileName,
    /// The library's text stream type (Appendix III).
    Stream,
    Istream,
    /// The type a cluster defines, named by the cluster (CLU §13.3). Every cluster type is
    /// distinct, so two cluster types are equal only when they name the same cluster.
    Cluster(Arc<ClusterType>),
}

impl PartialEq for TypeSpec {
    fn eq(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        match self {
            TypeSpec::Procedure(_) | TypeSpec::Iterator(_) | TypeSpec::Cluster(_) => {
                types_eq_worklist(vec![(self, other)])
            }
            TypeSpec::Null => matches!(other, TypeSpec::Null),
            TypeSpec::Bool => matches!(other, TypeSpec::Bool),
            TypeSpec::Int => matches!(other, TypeSpec::Int),
            TypeSpec::Real => matches!(other, TypeSpec::Real),
            TypeSpec::Char => matches!(other, TypeSpec::Char),
            TypeSpec::String => matches!(other, TypeSpec::String),
            TypeSpec::Any => matches!(other, TypeSpec::Any),
            TypeSpec::Date => matches!(other, TypeSpec::Date),
            TypeSpec::FileName => matches!(other, TypeSpec::FileName),
            TypeSpec::Istream => matches!(other, TypeSpec::Istream),
            TypeSpec::Stream => matches!(other, TypeSpec::Stream),
            TypeSpec::Parameter(a) => matches!(other, TypeSpec::Parameter(b) if a == b),
            TypeSpec::Array(a) => matches!(
                other,
                TypeSpec::Array(b)
                    if Arc::ptr_eq(a, b) || types_eq_worklist(vec![(a.as_ref(), b.as_ref())])
            ),
            TypeSpec::Sequence(a) => matches!(
                other,
                TypeSpec::Sequence(b)
                    if Arc::ptr_eq(a, b) || types_eq_worklist(vec![(a.as_ref(), b.as_ref())])
            ),
            TypeSpec::Record(a) => matches!(
                other,
                TypeSpec::Record(b) if Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref()
            ),
            TypeSpec::Oneof(a) => matches!(
                other,
                TypeSpec::Oneof(b) if Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref()
            ),
            TypeSpec::Variant(a) => matches!(
                other,
                TypeSpec::Variant(b) if Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref()
            ),
            TypeSpec::Struct(a) => matches!(
                other,
                TypeSpec::Struct(b) if Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref()
            ),
        }
    }
}

fn unordered_addrs<T>(a: &Arc<T>, b: &Arc<T>) -> (usize, usize) {
    let x = Arc::as_ptr(a).addr();
    let y = Arc::as_ptr(b).addr();
    if x <= y { (x, y) } else { (y, x) }
}

fn push_field_pairs<'a>(
    left: &'a [Field],
    right: &'a [Field],
    worklist: &mut Vec<(&'a TypeSpec, &'a TypeSpec)>,
) -> bool {
    if left.len() != right.len() {
        return false;
    }
    for (lhs, rhs) in left.iter().zip(right.iter()) {
        if lhs.name != rhs.name {
            return false;
        }
        worklist.push((&lhs.typ, &rhs.typ));
    }
    true
}

fn push_arc_fields<'a>(
    a: &'a Arc<Fields>,
    b: &'a Arc<Fields>,
    seen_fields: &mut HashSet<(usize, usize)>,
    worklist: &mut Vec<(&'a TypeSpec, &'a TypeSpec)>,
) -> bool {
    Arc::ptr_eq(a, b)
        || !seen_fields.insert(unordered_addrs(a, b))
        || push_field_pairs(&a.0, &b.0, worklist)
}

// Share subtrees across grouped fields and type equates via Arc, so structural equality
// memoizes visited Arc pairs to stay linear in DAG node count rather than tree-unrolling them.
fn types_eq_worklist<'a>(mut worklist: Vec<(&'a TypeSpec, &'a TypeSpec)>) -> bool {
    let mut seen_clusters = HashSet::new();
    let mut seen_procs = HashSet::new();
    let mut seen_elems = HashSet::new();
    let mut seen_fields = HashSet::new();
    while let Some((lhs, rhs)) = worklist.pop() {
        if std::ptr::eq(lhs, rhs) {
            continue;
        }
        let equal_node = match lhs {
            TypeSpec::Procedure(a) | TypeSpec::Iterator(a) => {
                let b = match (lhs, rhs) {
                    (TypeSpec::Procedure(_), TypeSpec::Procedure(b))
                    | (TypeSpec::Iterator(_), TypeSpec::Iterator(b)) => b,
                    _ => return false,
                };

                if Arc::ptr_eq(a, b) || !seen_procs.insert(unordered_addrs(a, b)) {
                    continue;
                }
                if a.args.len() != b.args.len()
                    || a.results.len() != b.results.len()
                    || a.signals.len() != b.signals.len()
                {
                    return false;
                }
                worklist.extend(a.args.iter().zip(&b.args));
                worklist.extend(a.results.iter().zip(&b.results));
                for (x, y) in a.signals.iter().zip(&b.signals) {
                    if x.name != y.name || x.types.len() != y.types.len() {
                        return false;
                    }
                    worklist.extend(x.types.iter().zip(&y.types));
                }
                true
            }
            TypeSpec::Null => matches!(rhs, TypeSpec::Null),
            TypeSpec::Bool => matches!(rhs, TypeSpec::Bool),
            TypeSpec::Int => matches!(rhs, TypeSpec::Int),
            TypeSpec::Real => matches!(rhs, TypeSpec::Real),
            TypeSpec::Char => matches!(rhs, TypeSpec::Char),
            TypeSpec::String => matches!(rhs, TypeSpec::String),
            TypeSpec::Any => matches!(rhs, TypeSpec::Any),
            TypeSpec::Date => matches!(rhs, TypeSpec::Date),
            TypeSpec::FileName => matches!(rhs, TypeSpec::FileName),
            TypeSpec::Istream => matches!(rhs, TypeSpec::Istream),
            TypeSpec::Stream => matches!(rhs, TypeSpec::Stream),
            TypeSpec::Cluster(a) => {
                let TypeSpec::Cluster(b) = rhs else {
                    return false;
                };
                if Arc::ptr_eq(a, b) || !seen_clusters.insert(unordered_addrs(a, b)) {
                    continue;
                }
                if a.name != b.name || a.actuals.len() != b.actuals.len() {
                    return false;
                }
                for (x, y) in a.actuals.iter().zip(&b.actuals) {
                    match (x, y) {
                        (Actual::Type(t), Actual::Type(u)) => worklist.push((t, u)),
                        _ if x != y => return false,
                        _ => {}
                    }
                }
                true
            }
            TypeSpec::Parameter(a) => matches!(rhs, TypeSpec::Parameter(b) if a == b),
            TypeSpec::Array(a) | TypeSpec::Sequence(a) => match (lhs, rhs) {
                (TypeSpec::Array(_), TypeSpec::Array(b))
                | (TypeSpec::Sequence(_), TypeSpec::Sequence(b)) => {
                    if !Arc::ptr_eq(a, b) && seen_elems.insert(unordered_addrs(a, b)) {
                        worklist.push((a.as_ref(), b.as_ref()));
                    }
                    true
                }
                _ => false,
            },
            TypeSpec::Record(a) => match rhs {
                TypeSpec::Record(b) => push_arc_fields(a, b, &mut seen_fields, &mut worklist),
                _ => false,
            },
            TypeSpec::Oneof(a) => match rhs {
                TypeSpec::Oneof(b) => push_arc_fields(a, b, &mut seen_fields, &mut worklist),
                _ => false,
            },
            TypeSpec::Variant(a) => match rhs {
                TypeSpec::Variant(b) => push_arc_fields(a, b, &mut seen_fields, &mut worklist),
                _ => false,
            },
            TypeSpec::Struct(a) => match rhs {
                TypeSpec::Struct(b) => push_arc_fields(a, b, &mut seen_fields, &mut worklist),
                _ => false,
            },
        };
        if !equal_node {
            return false;
        }
    }
    true
}

// Bound formatted output because shared Arc subtrees would otherwise expand
// exponentially when formatted into semantic or codegen diagnostics.
pub(super) const MAX_DISPLAY_NODES: usize = 64;

impl fmt::Display for TypeSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut budget = MAX_DISPLAY_NODES;
        fmt_type(self, f, &mut budget)
    }
}

pub(super) fn fmt_type(
    typ: &TypeSpec,
    f: &mut fmt::Formatter<'_>,
    budget: &mut usize,
) -> fmt::Result {
    if *budget == 0 {
        return f.write_str("...");
    }
    *budget -= 1;
    match typ {
        TypeSpec::Procedure(proc) | TypeSpec::Iterator(proc) => {
            let iterator = matches!(typ, TypeSpec::Iterator(_));
            f.write_str(if iterator { "itertype" } else { "proctype" })?;
            fmt_types(&proc.args, f, budget)?;
            if !proc.results.is_empty() {
                f.write_str(if iterator { " yields" } else { " returns" })?;
                fmt_types(&proc.results, f, budget)?;
            }
            if !proc.signals.is_empty() {
                f.write_str(" signals(")?;
                for (i, signal) in proc.signals.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    if *budget == 0 {
                        f.write_str("...")?;
                        break;
                    }
                    *budget -= 1;
                    f.write_str(&signal.name)?;
                    if !signal.types.is_empty() {
                        fmt_types(&signal.types, f, budget)?;
                    }
                }
                f.write_str(")")?;
            }
            Ok(())
        }
        TypeSpec::Null => f.write_str("Null"),
        TypeSpec::Bool => f.write_str("Bool"),
        TypeSpec::Int => f.write_str("Int"),
        TypeSpec::Real => f.write_str("Real"),
        TypeSpec::Char => f.write_str("Char"),
        TypeSpec::String => f.write_str("String"),
        TypeSpec::Any => f.write_str("Any"),
        TypeSpec::Date => f.write_str("Date"),
        TypeSpec::FileName => f.write_str("File_name"),
        TypeSpec::Istream => f.write_str("Istream"),
        TypeSpec::Stream => f.write_str("Stream"),
        TypeSpec::Cluster(cluster) => cluster.fmt_with_budget(f, budget),
        TypeSpec::Parameter(id) => f.write_str(&id.name),
        TypeSpec::Array(inner) => {
            f.write_str("Array(")?;
            fmt_type(inner, f, budget)?;
            f.write_str(")")
        }
        TypeSpec::Sequence(inner) => {
            f.write_str("Sequence(")?;
            fmt_type(inner, f, budget)?;
            f.write_str(")")
        }
        TypeSpec::Record(fields) => {
            f.write_str("Record(")?;
            fmt_fields(fields, f, budget)?;
            f.write_str(")")
        }
        TypeSpec::Oneof(fields) => {
            f.write_str("Oneof(")?;
            fmt_fields(fields, f, budget)?;
            f.write_str(")")
        }
        TypeSpec::Variant(fields) => {
            f.write_str("Variant(")?;
            fmt_fields(fields, f, budget)?;
            f.write_str(")")
        }
        TypeSpec::Struct(fields) => {
            f.write_str("Struct(")?;
            fmt_fields(fields, f, budget)?;
            f.write_str(")")
        }
    }
}

fn fmt_types(types: &[TypeSpec], f: &mut fmt::Formatter<'_>, budget: &mut usize) -> fmt::Result {
    f.write_str("(")?;
    for (i, typ) in types.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        if *budget == 0 {
            f.write_str("...")?;
            break;
        }
        fmt_type(typ, f, budget)?;
    }
    f.write_str(")")
}

fn fmt_fields(fields: &Fields, f: &mut fmt::Formatter<'_>, budget: &mut usize) -> fmt::Result {
    f.write_str("{")?;
    for (i, field) in fields.0.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        if *budget == 0 {
            f.write_str("...")?;
            break;
        }
        write!(f, "{}: ", field.name)?;
        fmt_type(&field.typ, f, budget)?;
    }
    f.write_str("}")
}

impl TypeSpec {
    pub(crate) fn fields(&self) -> Option<&Arc<Fields>> {
        match self {
            Self::Record(fields)
            | Self::Struct(fields)
            | Self::Oneof(fields)
            | Self::Variant(fields) => Some(fields),
            _ => None,
        }
    }

    /// The type of `force[target]` (CLU §10.11).
    pub(crate) fn force(target: TypeSpec) -> Self {
        Self::Procedure(Arc::new(RoutineType {
            args: vec![Self::Any],
            results: vec![target],
            signals: vec![ExceptionSpec {
                name: "wrong_type".to_owned(),
                types: vec![],
            }],
        }))
    }

    /// Convert a parser type, which may name types, into the semantic tree's own copy.
    /// `named` resolves each name in the scope the type spec appears in, and `rep` is the rep of
    /// the enclosing cluster, if any.
    pub(super) fn resolve(
        typ: &ast::TypeSpec,
        rep: Option<&TypeSpec>,
        named: &impl Fn(&str, &[ast::Spanned<ast::Constant>]) -> Result<TypeSpec, SemanticError>,
    ) -> Result<Self, SemanticError> {
        let routine = |args: &[ast::TypeSpec],
                       results: &[ast::TypeSpec],
                       exceptions: &[ast::ExceptionSpec]|
         -> Result<_, SemanticError> {
            let resolve = |types: &[ast::TypeSpec]| {
                types
                    .iter()
                    .map(|t| Self::resolve(t, rep, named))
                    .collect::<Result<Vec<_>, _>>()
            };
            let args = resolve(args)?;
            let results = resolve(results)?;
            let mut signals = Vec::new();
            let mut names = HashSet::new();
            for signal in exceptions {
                check_signal_name(&mut names, &signal.name)?;
                signals.push(ExceptionSpec {
                    name: signal.name.clone(),
                    types: resolve(&signal.types)?,
                });
            }
            signals.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(Arc::new(RoutineType {
                args,
                results,
                signals,
            }))
        };
        Ok(match typ {
            ast::TypeSpec::Procedure(p) => {
                Self::Procedure(routine(&p.args, &p.returns, &p.signals)?)
            }
            ast::TypeSpec::Iterator(i) => Self::Iterator(routine(&i.args, &i.yields, &i.signals)?),
            ast::TypeSpec::Null => TypeSpec::Null,
            ast::TypeSpec::Bool => TypeSpec::Bool,
            ast::TypeSpec::Int => TypeSpec::Int,
            ast::TypeSpec::Real => TypeSpec::Real,
            ast::TypeSpec::Char => TypeSpec::Char,
            ast::TypeSpec::String => TypeSpec::String,
            ast::TypeSpec::Any => TypeSpec::Any,
            ast::TypeSpec::Array(inner) => {
                TypeSpec::Array(Arc::new(Self::resolve(inner, rep, named)?))
            }
            ast::TypeSpec::Sequence(inner) => {
                TypeSpec::Sequence(Arc::new(Self::resolve(inner, rep, named)?))
            }
            ast::TypeSpec::Record(fields) => TypeSpec::Record(Self::resolve_fields(
                fields,
                rep,
                named,
                SemanticError::DuplicateField,
            )?),
            ast::TypeSpec::Oneof(fields) => TypeSpec::Oneof(Self::resolve_fields(
                fields,
                rep,
                named,
                SemanticError::DuplicateTag,
            )?),
            ast::TypeSpec::Variant(fields) => TypeSpec::Variant(Self::resolve_fields(
                fields,
                rep,
                named,
                SemanticError::DuplicateTag,
            )?),
            ast::TypeSpec::Struct(fields) => TypeSpec::Struct(Self::resolve_fields(
                fields,
                rep,
                named,
                SemanticError::DuplicateField,
            )?),
            ast::TypeSpec::Instance(name, args) => named(name, args)?,
            ast::TypeSpec::Named(name) => named(name, &[])?,
            ast::TypeSpec::Rep => rep.cloned().ok_or(SemanticError::RepOutsideCluster)?,
            // A routine's heading handles a whole `cvt` type before resolving the others.
            ast::TypeSpec::Cvt => return Err(SemanticError::MisplacedCvt),
        })
    }

    fn resolve_fields(
        specs: &[ast::FieldSpec],
        rep: Option<&TypeSpec>,
        named: &impl Fn(&str, &[ast::Spanned<ast::Constant>]) -> Result<TypeSpec, SemanticError>,
        duplicate: fn(String) -> SemanticError,
    ) -> Result<Arc<Fields>, SemanticError> {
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
                    return Err(duplicate(name.clone()));
                }
            }
        }

        let mut fields = Vec::with_capacity(total_fields);
        for spec in specs {
            // `typ.clone()` is O(1) for nested compound types because Array/Record/Struct wrap Arc.
            let typ = Self::resolve(&spec.typ, rep, named)?;
            for name in &spec.names {
                fields.push(Field {
                    name: name.clone(),
                    typ: typ.clone(),
                });
            }
        }
        Fields::new(fields).map(Arc::new)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum IteratorTarget {
    Indirect(Box<TypedExpression>),
    Routine(String),
    Builtin(ResolvedOp),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Return(Vec<TypedExpression>),
    Yield(Vec<TypedExpression>),
    /// `signal name(values)`: ends the routine and raises `name` in its caller (§12.1).
    Signal {
        name: String,
        values: Vec<TypedExpression>,
    },
    /// `exit name(values)`: transfers control to the closest enclosing `when name` handler (§12.4).
    Exit {
        name: String,
        values: Vec<TypedExpression>,
    },
    /// `statement except { when ... } [ others ... ] end` (§12.2).
    Except {
        statement: Box<Statement>,
        handlers: Vec<WhenHandler>,
        others: Option<OthersHandler>,
    },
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
    For {
        declares: bool,
        vars: Vec<(String, TypeSpec)>,
        iterator: IteratorTarget,
        args: Vec<TypedExpression>,
        body: Body,
    },
    While {
        condition: TypedExpression,
        body: Body,
    },
    /// `tagcase subject tag_arm ... [ others : body ] end` (§11.6). The arms name each tag of the
    /// subject's type at most once, and `others` is present exactly when some tag has no arm.
    TagCase {
        subject: TypedExpression,
        arms: Vec<TagArm>,
        others: Option<Body>,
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

/// One `tag name, ... [ ( idn : type_spec ) ] : body` arm of a `tagcase` statement (§11.6).
#[derive(Debug, Clone, PartialEq)]
pub struct TagArm {
    /// The canonical indices of the arm's tags, the numbers a oneof or variant object stores as
    /// its tag.
    pub tags: Vec<usize>,
    /// The variable that receives the value component, and its type.
    pub binding: Option<(String, TypeSpec)>,
    pub body: Body,
}

/// Arguments bound by a `when` handler: typed variables, or `(*)` discarding carried values
/// (§12.2).
#[derive(Debug, Clone, PartialEq)]
pub enum HandlerArgs {
    Vars(Vec<(String, TypeSpec)>),
    Ignored,
}

/// One `when name, ... [ ( decl, ... ) | (*) ] : body` branch of an `except` statement (§12.2).
#[derive(Debug, Clone, PartialEq)]
pub struct WhenHandler {
    pub names: Vec<String>,
    pub args: HandlerArgs,
    pub body: Body,
}

/// Optional `others [ ( idn : type_spec ) ] : body` branch of an `except` statement (§12.2).
#[derive(Debug, Clone, PartialEq)]
pub struct OthersHandler {
    pub var: Option<String>,
    pub body: Body,
}

/// Typed expressions are expressions that have a type associated with them.  This is extra information that is
/// computed during the semantic analysis phase.
#[derive(Debug, Clone, PartialEq)]
pub struct TypedExpression {
    pub typ: TypeSpec,
    pub exp: Expression,
}

impl TypedExpression {
    /// This value as an `any`.
    pub(super) fn into_any(self) -> Self {
        if self.typ == TypeSpec::Any {
            return self;
        }
        Self {
            typ: TypeSpec::Any,
            exp: Expression::ToAny(Box::new(self)),
        }
    }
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
    /// A value of a cluster's rep viewed as the cluster's type: `up(e)`, or a value that a
    /// routine returns or signals in a `cvt` position (CLU §10.10, §13.3).
    Up(Box<TypedExpression>),
    /// A value of a cluster's type viewed as its rep: `down(e)` (CLU §10.10).
    Down(Box<TypedExpression>),
    /// A value of another type assigned to an `any` (CLU §9.1). When that type is a type
    /// parameter, the value may turn out to be an `any` already.
    ToAny(Box<TypedExpression>),
}

/// One `name, ... : value` group in a record or struct constructor, with its target fields
/// mapped to their canonical indices in the type's `Fields`. A field of type `any` can take a
/// value of another type. Code generation converts it, since the group's fields can differ in type.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldInit {
    pub indices: Vec<usize>,
    pub value: TypedExpression,
}

/// Primaries, as defined in the spec, are the building-block expressions that have value on their
/// own. Examples of a primary is a literal, invocations, constructors, etc.  they are not
/// syntheses of multiple expressions,
#[derive(Debug, Clone, PartialEq)]
pub enum Primary {
    Required(usize),
    Parameter(Arc<FormalId>),
    Nil,
    BoolLiteral(bool),
    IntLiteral(i64),
    RealLiteral(f64),
    CharLiteral(CluChar),
    StringLiteral(CluString),
    Identifier(String),
    /// A variable read that may raise failure("uninitialized variable") (§8.2.1).
    CheckedIdentifier(String),
    /// A named routine used as a value, identified by its lookup key.
    RoutineRef(String),
    Instance(Arc<Instance>),
    /// A built-in operation used as a routine value (§10.3).
    BuiltinRef(ResolvedOp),
    /// `force[type_spec]` (§10.11).
    Force(TypeSpec),
    /// An invocation target evaluated before the arguments (§10.4).
    Indirect(Box<TypedExpression>),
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
    /// `sequence[elem_type]$[vals]`. Desugaring replaces this with built-in calls, so it never
    /// reaches code generation.
    SequenceConstructor {
        elem_type: TypeSpec,
        vals: Vec<TypedExpression>,
    },
    /// `typ${ name, ... : expr, ... }` for a record or struct type (CLU §10.6.3, §10.6.4).
    /// Groups remain unexpanded in source order until code generation, which evaluates `value`
    /// once per index in left-to-right order.
    FieldConstructor {
        typ: TypeSpec,
        fields: Vec<FieldInit>,
    },
}

// Implementations for the AST nodes
impl Statement {
    /// Returns `true` if this statement always ends its basic block, so nothing after it in the
    /// same body runs. `break` and `continue` count: they leave the block, though not the routine.
    pub fn terminates(&self) -> bool {
        match self {
            Statement::Return(_)
            | Statement::Signal { .. }
            | Statement::Exit { .. }
            | Statement::Break
            | Statement::Continue => true,
            Statement::If { then, else_, .. } => {
                // An if statement terminates only if both branches exist and both terminate
                then.terminates() && else_.as_ref().is_some_and(|e| e.terminates())
            }
            // A block runs its body inline, so it terminates whenever its body does.
            Statement::Block(body) => body.terminates(),
            Statement::Except {
                statement,
                handlers,
                others,
            } => {
                statement.terminates()
                    && handlers.iter().all(|handler| handler.body.terminates())
                    && others.as_ref().is_none_or(|o| o.body.terminates())
            }
            // Every tag reaches an arm or `others`, so control leaves through one of their bodies.
            Statement::TagCase { arms, others, .. } => {
                arms.iter().all(|arm| arm.body.terminates())
                    && others.as_ref().is_none_or(Body::terminates)
            }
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
    use super::{
        Body, Expression, Field, Fields, HandlerArgs, OthersHandler, Primary, Statement, TypeSpec,
        TypedExpression, WhenHandler,
    };
    use crate::parser::ast;
    use crate::semantic::error::SemanticError;

    fn block(statements: Vec<Statement>) -> Statement {
        Statement::Block(Body { statements })
    }

    #[test]
    fn block_terminates_only_when_its_body_does() {
        assert!(!block(vec![]).terminates());
        assert!(
            !block(vec![Statement::Decl {
                vars: vec!["x".to_owned()],
                typ: TypeSpec::Int,
            }])
            .terminates()
        );
        assert!(block(vec![Statement::Return(vec![])]).terminates());
        assert!(!Statement::Yield(vec![]).terminates());
        assert!(!block(vec![Statement::Yield(vec![])]).terminates());
        assert!(
            block(vec![Statement::Signal {
                name: "e".to_owned(),
                values: vec![],
            }])
            .terminates()
        );
        assert!(
            block(vec![Statement::Exit {
                name: "e".to_owned(),
                values: vec![],
            }])
            .terminates()
        );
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
    fn except_terminates_only_when_statement_and_all_handlers_do() {
        let ret = Statement::Return(vec![]);
        let noop = Statement::Decl {
            vars: vec!["x".to_owned()],
            typ: TypeSpec::Int,
        };
        let handler = |body: Body| WhenHandler {
            names: vec!["e".to_owned()],
            args: HandlerArgs::Vars(vec![]),
            body,
        };

        assert!(
            Statement::Except {
                statement: Box::new(ret.clone()),
                handlers: vec![],
                others: None,
            }
            .terminates()
        );
        assert!(
            Statement::Except {
                statement: Box::new(ret.clone()),
                handlers: vec![handler(returning_block()), handler(returning_block())],
                others: None,
            }
            .terminates()
        );
        assert!(
            Statement::Except {
                statement: Box::new(ret.clone()),
                handlers: vec![handler(returning_block())],
                others: Some(OthersHandler {
                    var: None,
                    body: returning_block(),
                }),
            }
            .terminates()
        );
        assert!(
            !Statement::Except {
                statement: Box::new(noop.clone()),
                handlers: vec![handler(returning_block())],
                others: None,
            }
            .terminates()
        );
        assert!(
            !Statement::Except {
                statement: Box::new(ret.clone()),
                handlers: vec![
                    handler(returning_block()),
                    handler(Body {
                        statements: vec![noop.clone()],
                    }),
                ],
                others: None,
            }
            .terminates()
        );
        assert!(
            !Statement::Except {
                statement: Box::new(ret),
                handlers: vec![handler(returning_block())],
                others: Some(OthersHandler {
                    var: None,
                    body: Body {
                        statements: vec![noop],
                    },
                }),
            }
            .terminates()
        );
    }

    #[test]
    fn fields_enforce_non_empty_source_order_duplicates_and_canonical_order() {
        assert_eq!(size_of::<TypeSpec>(), 16);
        assert_eq!(Fields::new(vec![]), Err(SemanticError::InvalidState));
        assert_eq!(
            Fields::new(vec![Field {
                name: String::new(),
                typ: TypeSpec::Int,
            }]),
            Err(SemanticError::InvalidState)
        );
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
            TypeSpec::resolve(&empty_spec, None, &|_, _| Err(SemanticError::InvalidState)),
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

    #[test]
    fn field_group_shares_resolved_subtree_across_names() {
        use std::sync::Arc;

        let no_names =
            |_: &str, _: &[ast::Spanned<ast::Constant>]| Err(SemanticError::InvalidState);

        let rec_ast = ast::TypeSpec::Record(vec![ast::FieldSpec {
            names: vec!["a".to_owned(), "b".to_owned()],
            typ: ast::TypeSpec::Record(vec![ast::FieldSpec {
                names: vec!["x".to_owned()],
                typ: ast::TypeSpec::Int,
            }]),
        }]);
        let TypeSpec::Record(rec_fields) = TypeSpec::resolve(&rec_ast, None, &no_names).unwrap()
        else {
            panic!("expected record");
        };
        let [
            Field {
                typ: TypeSpec::Record(left),
                ..
            },
            Field {
                typ: TypeSpec::Record(right),
                ..
            },
        ] = rec_fields.as_slice()
        else {
            panic!("expected two record fields");
        };
        assert!(Arc::ptr_eq(left, right));

        let struct_ast = ast::TypeSpec::Struct(vec![ast::FieldSpec {
            names: vec!["a".to_owned(), "b".to_owned()],
            typ: ast::TypeSpec::Struct(vec![ast::FieldSpec {
                names: vec!["x".to_owned()],
                typ: ast::TypeSpec::Int,
            }]),
        }]);
        let TypeSpec::Struct(struct_fields) =
            TypeSpec::resolve(&struct_ast, None, &no_names).unwrap()
        else {
            panic!("expected struct");
        };
        let [
            Field {
                typ: TypeSpec::Struct(left),
                ..
            },
            Field {
                typ: TypeSpec::Struct(right),
                ..
            },
        ] = struct_fields.as_slice()
        else {
            panic!("expected two struct fields");
        };
        assert!(Arc::ptr_eq(left, right));

        let arr_ast = ast::TypeSpec::Record(vec![ast::FieldSpec {
            names: vec!["a".to_owned(), "b".to_owned()],
            typ: ast::TypeSpec::Array(Box::new(ast::TypeSpec::Int)),
        }]);
        let TypeSpec::Record(arr_fields) = TypeSpec::resolve(&arr_ast, None, &no_names).unwrap()
        else {
            panic!("expected record");
        };
        let [
            Field {
                typ: TypeSpec::Array(left),
                ..
            },
            Field {
                typ: TypeSpec::Array(right),
                ..
            },
        ] = arr_fields.as_slice()
        else {
            panic!("expected two array fields");
        };
        assert!(Arc::ptr_eq(left, right));
    }

    #[test]
    fn nested_field_groups_and_chained_equates_compare_in_linear_time() {
        use std::fmt::Write as _;

        use super::TopLevelItem;
        use crate::testing::utils::analyze_str;

        fn nested_group(depth: usize, names: [&str; 2], leaf: ast::TypeSpec) -> ast::TypeSpec {
            let mut typ = leaf;
            for _ in 0..depth {
                typ = ast::TypeSpec::Record(vec![ast::FieldSpec {
                    names: vec![names[0].to_owned(), names[1].to_owned()],
                    typ,
                }]);
            }
            typ
        }

        fn nested_array_group(depth: usize, leaf: ast::TypeSpec) -> ast::TypeSpec {
            let mut typ = leaf;
            for _ in 0..depth {
                typ = ast::TypeSpec::Record(vec![ast::FieldSpec {
                    names: vec!["a".to_owned(), "b".to_owned()],
                    typ: ast::TypeSpec::Array(Box::new(typ)),
                }]);
            }
            typ
        }

        let no_names =
            |_: &str, _: &[ast::Spanned<ast::Constant>]| Err(SemanticError::InvalidState);
        let t_ab = TypeSpec::resolve(
            &nested_group(32, ["a", "b"], ast::TypeSpec::Int),
            None,
            &no_names,
        )
        .unwrap();
        let t_ba = TypeSpec::resolve(
            &nested_group(32, ["b", "a"], ast::TypeSpec::Int),
            None,
            &no_names,
        )
        .unwrap();
        let t_bool = TypeSpec::resolve(
            &nested_group(32, ["a", "b"], ast::TypeSpec::Bool),
            None,
            &no_names,
        )
        .unwrap();
        assert!(t_ab == t_ba && t_ba == t_ab);
        assert!(t_ab != t_bool && t_bool != t_ab);

        let arr_int_a =
            TypeSpec::resolve(&nested_array_group(32, ast::TypeSpec::Int), None, &no_names)
                .unwrap();
        let arr_int_b =
            TypeSpec::resolve(&nested_array_group(32, ast::TypeSpec::Int), None, &no_names)
                .unwrap();
        let arr_bool = TypeSpec::resolve(
            &nested_array_group(32, ast::TypeSpec::Bool),
            None,
            &no_names,
        )
        .unwrap();
        assert!(arr_int_a == arr_int_b && arr_int_b == arr_int_a);
        assert!(arr_int_a != arr_bool && arr_bool != arr_int_a);

        let mut src = String::from("t0 = int\nu0 = int\nv0 = bool\n");
        for i in 1..=32 {
            let prev = i - 1;
            writeln!(src, "t{i} = record[a, b: t{prev}]").unwrap();
            writeln!(src, "u{i} = record[b, a: u{prev}]").unwrap();
            writeln!(src, "v{i} = record[a, b: v{prev}]").unwrap();
        }
        src.push_str(
            "check = proc (x: t32, y: u32, z: v32)\n\
             \tx := y\n\
             end check\n",
        );

        let (module, _) = analyze_str(&src);
        let module = module.expect("chained diamond equates should analyze");
        let check_proc = module
            .components
            .iter()
            .find_map(|item| match item {
                TopLevelItem::Procedure(proc) if proc.name == "check" => Some(proc),
                _ => None,
            })
            .expect("check procedure should exist");
        assert!(
            check_proc.arg_list[0].typ == check_proc.arg_list[1].typ
                && check_proc.arg_list[1].typ == check_proc.arg_list[0].typ
        );
        assert!(
            check_proc.arg_list[0].typ != check_proc.arg_list[2].typ
                && check_proc.arg_list[2].typ != check_proc.arg_list[0].typ
        );
    }

    #[test]
    fn partial_eq_checks_both_sides_of_shared_subtrees() {
        use std::sync::Arc;

        fn rec(fields: Vec<(&str, TypeSpec)>) -> TypeSpec {
            TypeSpec::Record(Arc::new(
                Fields::new(
                    fields
                        .into_iter()
                        .map(|(name, typ)| Field {
                            name: name.to_owned(),
                            typ,
                        })
                        .collect(),
                )
                .unwrap(),
            ))
        }

        let shared_t = rec(vec![("x", TypeSpec::Int)]);
        let eq_t_1 = rec(vec![("x", TypeSpec::Int)]);
        let eq_t_2 = rec(vec![("x", TypeSpec::Int)]);
        let diff_v = rec(vec![("x", TypeSpec::Bool)]);

        // Place mismatches in `a` as well as `b` (LIFO pop order visits `b` first) so
        // an equal subtree in `b` is memoized or pointer-matched before reaching a mismatch.
        let left_shared = rec(vec![("a", shared_t.clone()), ("b", shared_t.clone())]);
        let right_mismatch_b = rec(vec![("a", eq_t_1.clone()), ("b", diff_v.clone())]);
        let right_mismatch_a = rec(vec![("a", diff_v.clone()), ("b", eq_t_1.clone())]);
        let right_shared_arc_then_mismatch =
            rec(vec![("a", diff_v.clone()), ("b", shared_t.clone())]);
        let right_equal = rec(vec![("a", eq_t_1), ("b", eq_t_2)]);
        assert!(left_shared != right_mismatch_b && right_mismatch_b != left_shared);
        assert!(left_shared != right_mismatch_a && right_mismatch_a != left_shared);
        assert!(
            left_shared != right_shared_arc_then_mismatch
                && right_shared_arc_then_mismatch != left_shared
        );
        assert!(left_shared == right_equal && right_equal == left_shared);

        let arr_t = TypeSpec::Array(Arc::new(shared_t));
        let arr_eq_t = TypeSpec::Array(Arc::new(rec(vec![("x", TypeSpec::Int)])));
        let arr_diff_v = TypeSpec::Array(Arc::new(diff_v));
        let left_arr_shared = rec(vec![("a", arr_t.clone()), ("b", arr_t.clone())]);
        let right_arr_mismatch_b = rec(vec![("a", arr_eq_t.clone()), ("b", arr_diff_v.clone())]);
        let right_arr_mismatch_a = rec(vec![("a", arr_diff_v.clone()), ("b", arr_eq_t)]);
        let right_arr_shared_arc_then_mismatch = rec(vec![("a", arr_diff_v), ("b", arr_t)]);
        assert!(left_arr_shared != right_arr_mismatch_b && right_arr_mismatch_b != left_arr_shared);
        assert!(left_arr_shared != right_arr_mismatch_a && right_arr_mismatch_a != left_arr_shared);
        assert!(
            left_arr_shared != right_arr_shared_arc_then_mismatch
                && right_arr_shared_arc_then_mismatch != left_arr_shared
        );
    }

    #[test]
    fn shared_cluster_actuals_are_visited_once_per_type() {
        use super::{Actual, ClusterType};

        let nested = |leaf| {
            (0..32).fold(leaf, |t: TypeSpec, _| {
                TypeSpec::Cluster(
                    ClusterType {
                        name: "pair".into(),
                        actuals: vec![Actual::Type(t.clone()), Actual::Type(t)],
                    }
                    .into(),
                )
            })
        };
        let typ = nested(TypeSpec::Int);
        assert!(typ == nested(TypeSpec::Int));
        assert!(typ != nested(TypeSpec::Bool));
        assert!(typ.formal().is_none());
        assert!(typ.to_string().contains("..."));
    }

    #[test]
    fn diagnostic_display_stays_bounded_for_deep_shared_types() {
        use std::fmt::Write as _;
        use std::sync::Arc;

        use crate::testing::utils::analyze_str;

        let no_names =
            |_: &str, _: &[ast::Spanned<ast::Constant>]| Err(SemanticError::InvalidState);
        let small_types = [
            TypeSpec::Int,
            TypeSpec::Array(Arc::new(TypeSpec::Int)),
            TypeSpec::resolve(
                &ast::TypeSpec::Record(vec![
                    ast::FieldSpec {
                        names: vec!["x".to_owned()],
                        typ: ast::TypeSpec::Int,
                    },
                    ast::FieldSpec {
                        names: vec!["y".to_owned()],
                        typ: ast::TypeSpec::Bool,
                    },
                ]),
                None,
                &no_names,
            )
            .unwrap(),
            TypeSpec::resolve(
                &ast::TypeSpec::Struct(vec![ast::FieldSpec {
                    names: vec!["a".to_owned()],
                    typ: ast::TypeSpec::Array(Box::new(ast::TypeSpec::Char)),
                }]),
                None,
                &no_names,
            )
            .unwrap(),
        ];
        for typ in &small_types {
            assert_eq!(typ.to_string(), format!("{typ:?}"));
        }

        let mut mismatch_src = String::from("t0 = int\nv0 = bool\n");
        let mut unknown_op_src = String::from("t0 = int\n");
        for i in 1..=32 {
            let prev = i - 1;
            writeln!(mismatch_src, "t{i} = record[a, b: t{prev}]").unwrap();
            writeln!(mismatch_src, "v{i} = record[a, b: v{prev}]").unwrap();
            writeln!(unknown_op_src, "t{i} = record[a, b: t{prev}]").unwrap();
        }
        mismatch_src.push_str(
            "check = proc (x: t32, z: v32)\n\
             \tx := z\n\
             end check\n",
        );
        unknown_op_src.push_str(
            "check = proc ()\n\
             \tt32$nosuch()\n\
             end check\n",
        );

        fn unwrap_located(err: SemanticError) -> SemanticError {
            match err {
                SemanticError::Located { error, .. } => *error,
                other => other,
            }
        }

        let (res, _) = analyze_str(&mismatch_src);
        match unwrap_located(res.expect_err("deep type mismatch should error")) {
            SemanticError::TypeMismatch(got, want) => {
                assert!(got.len() < 4096, "got len too large: {}", got.len());
                assert!(want.len() < 4096, "want len too large: {}", want.len());
                assert!(got.contains("..."), "expected ellipsis in got: {got}");
                assert!(want.contains("..."), "expected ellipsis in want: {want}");
            }
            other => panic!("expected TypeMismatch, got {other:?}"),
        }

        let (res, _) = analyze_str(&unknown_op_src);
        match unwrap_located(res.expect_err("deep unknown operation should error")) {
            SemanticError::UnknownOperation { typ, .. } => {
                assert!(typ.len() < 4096, "typ len too large: {}", typ.len());
                assert!(typ.contains("..."), "expected ellipsis in typ: {typ}");
            }
            other => panic!("expected UnknownOperation, got {other:?}"),
        }
    }
}
