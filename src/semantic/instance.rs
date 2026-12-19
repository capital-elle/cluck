//! Substitution at a use of a parameterized definition (§13.4).

use super::error::SemanticError;
use super::sem_tree::{ExceptionSpec, Fields, FormalId, Parameter, TypeSpec};
use crate::lex::{CluChar, CluString};
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Actual {
    Type(TypeSpec),
    Parameter(Arc<FormalId>),
    Int(i64),
    Real(u64),
    Bool(bool),
    Char(CluChar),
    String(CluString),
    Null,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ClusterType {
    pub name: String,
    pub actuals: Vec<Actual>,
}

impl From<String> for ClusterType {
    fn from(name: String) -> Self {
        Self {
            name,
            actuals: vec![],
        }
    }
}

impl fmt::Debug for ClusterType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.actuals.is_empty() {
            return self.name.fmt(f);
        }
        f.debug_tuple(&self.name).field(&self.actuals).finish()
    }
}

impl fmt::Display for ClusterType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut budget = super::sem_tree::MAX_DISPLAY_NODES;
        self.fmt_with_budget(f, &mut budget)
    }
}

impl ClusterType {
    pub(super) fn fmt_with_budget(
        &self,
        f: &mut fmt::Formatter<'_>,
        budget: &mut usize,
    ) -> fmt::Result {
        f.write_str(&self.name)?;
        Arguments(&self.actuals).fmt_with_budget(f, budget)
    }
}

pub(super) struct Arguments<'a>(pub &'a [Actual]);

impl fmt::Display for Arguments<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut budget = super::sem_tree::MAX_DISPLAY_NODES;
        self.fmt_with_budget(f, &mut budget)
    }
}

impl Arguments<'_> {
    fn fmt_with_budget(&self, f: &mut fmt::Formatter<'_>, budget: &mut usize) -> fmt::Result {
        if !self.0.is_empty() {
            f.write_str("[")?;
            for (i, actual) in self.0.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                if *budget == 0 {
                    f.write_str("...")?;
                    break;
                }
                match actual {
                    Actual::Type(t) => super::sem_tree::fmt_type(t, f, budget)?,
                    Actual::Parameter(id) => f.write_str(&id.name)?,
                    Actual::Int(n) => write!(f, "{n}")?,
                    Actual::Real(bits) => write!(f, "{}", f64::from_bits(*bits))?,
                    Actual::Char(c) => write!(f, "{c:?}")?,
                    Actual::Bool(b) => write!(f, "{b}")?,
                    Actual::String(s) => write!(f, "{s:?}")?,
                    Actual::Null => f.write_str("nil")?,
                }
            }
            f.write_str("]")?;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct Instance {
    pub operations: super::requirements::Operations,
    pub fingerprint: u64,
    pub name: String,
    pub enclosing: Option<Arc<ClusterType>>,
    pub actuals: Vec<Actual>,
}

impl PartialEq for Instance {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.fingerprint == other.fingerprint
            && self.actuals == other.actuals
            && self.enclosing == other.enclosing
    }
}

impl fmt::Debug for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("Instance");
        d.field("fingerprint", &self.fingerprint)
            .field("name", &self.name)
            .field("enclosing", &self.enclosing)
            .field("actuals", &self.actuals);
        if !self.operations.slots.is_empty() {
            d.field("operations", &self.operations);
        }
        d.finish()
    }
}

pub(super) fn check_parameter_count(
    name: &str,
    expected: usize,
    got: usize,
) -> Result<(), SemanticError> {
    if got == expected {
        Ok(())
    } else if got == 0 {
        Err(SemanticError::MissingParameters(name.into()))
    } else {
        Err(SemanticError::InvalidActuals(format!(
            "'{name}' expects {expected} parameter{}, got {got}",
            if expected == 1 { "" } else { "s" }
        )))
    }
}

impl Parameter {
    pub fn id(&self) -> &Arc<FormalId> {
        match self {
            Self::Type(id) | Self::Constant(id, _) => id,
        }
    }
    pub fn symbolic(&self) -> Actual {
        match self {
            Self::Type(id) => Actual::Type(TypeSpec::Parameter(id.clone())),
            Self::Constant(id, _) => Actual::Parameter(id.clone()),
        }
    }
}

impl TypeSpec {
    // Equates and grouped fields can share a whole subtree. The address is only
    // a lookup key during one traversal, never part of a CLU type's identity.
    pub(crate) fn shared_node(&self) -> Option<Node> {
        let ptr = match self {
            Self::Array(t) | Self::Sequence(t) => Arc::as_ptr(t).cast(),
            Self::Record(f) | Self::Struct(f) | Self::Oneof(f) | Self::Variant(f) => {
                Arc::as_ptr(f).cast()
            }
            Self::Procedure(r) | Self::Iterator(r) => Arc::as_ptr(r).cast(),
            Self::Cluster(c) => Arc::as_ptr(c).cast(),
            _ => return None,
        };
        Some((std::mem::discriminant(self), ptr))
    }
}

pub(super) fn substitute(typ: &TypeSpec, bindings: &[(&Parameter, &Actual)]) -> TypeSpec {
    let mut seen = std::collections::HashMap::new();
    replace(typ, bindings, &mut seen)
}

pub(crate) type Node = (std::mem::Discriminant<TypeSpec>, *const ());

fn replace(
    typ: &TypeSpec,
    bindings: &[(&Parameter, &Actual)],
    seen: &mut std::collections::HashMap<Node, TypeSpec>,
) -> TypeSpec {
    let key = typ.shared_node();
    if let Some(cached) = key.and_then(|k| seen.get(&k)) {
        return cached.clone();
    }
    let get = |id: &FormalId| {
        bindings
            .iter()
            .find(|(p, _)| p.id().as_ref() == id)
            .map(|(_, a)| *a)
    };
    let mut visit = |t: &mut TypeSpec| *t = replace(t, bindings, seen);
    let mut result = typ.clone();
    match &mut result {
        TypeSpec::Parameter(id) => {
            if let Some(Actual::Type(t)) = get(id) {
                return t.clone();
            }
        }
        TypeSpec::Cluster(c) => {
            for a in &mut Arc::make_mut(c).actuals {
                match a {
                    Actual::Type(t) => visit(t),
                    Actual::Parameter(id) => {
                        if let Some(value) = get(id) {
                            *a = value.clone()
                        }
                    }
                    _ => {}
                }
            }
        }
        TypeSpec::Array(t) | TypeSpec::Sequence(t) => *t = Arc::new(replace(t, bindings, seen)),
        TypeSpec::Record(fields)
        | TypeSpec::Struct(fields)
        | TypeSpec::Variant(fields)
        | TypeSpec::Oneof(fields) => {
            let fields: &mut Fields = Arc::make_mut(fields);
            for field in &mut fields.0 {
                visit(&mut field.typ)
            }
        }
        TypeSpec::Procedure(r) | TypeSpec::Iterator(r) => {
            let r = Arc::make_mut(r);
            r.args.iter_mut().chain(&mut r.results).for_each(&mut visit);
            for ExceptionSpec { types, .. } in &mut r.signals {
                types.iter_mut().for_each(&mut visit);
            }
        }
        _ => {}
    }
    if let Some(key) = key {
        seen.insert(key, result.clone());
    }
    result
}

impl Instance {
    pub(super) fn formal(&self) -> Option<&FormalId> {
        let mut seen = HashSet::new();
        self.actuals
            .iter()
            .chain(self.enclosing.iter().flat_map(|c| &c.actuals))
            .find_map(|a| a.find_formal(&mut seen, None))
    }
}

impl Actual {
    pub(super) fn as_type(&self) -> Option<&TypeSpec> {
        match self {
            Self::Type(t) => Some(t),
            _ => None,
        }
    }

    fn find_formal(
        &self,
        seen: &mut HashSet<Node>,
        wanted: Option<&FormalId>,
    ) -> Option<&FormalId> {
        match self {
            Self::Type(t) => t.find_formal(seen, wanted),
            Self::Parameter(id) if wanted.is_none_or(|other| other == id.as_ref()) => Some(id),
            _ => None,
        }
    }
}

impl TypeSpec {
    pub(super) fn mentions(&self, id: &FormalId) -> bool {
        self.find_formal(&mut HashSet::new(), Some(id)).is_some()
    }

    pub(crate) fn formal(&self) -> Option<&FormalId> {
        self.find_formal(&mut HashSet::new(), None)
    }

    fn find_formal(
        &self,
        seen: &mut HashSet<Node>,
        wanted: Option<&FormalId>,
    ) -> Option<&FormalId> {
        if self.shared_node().is_some_and(|key| !seen.insert(key)) {
            return None;
        }
        match self {
            Self::Parameter(id) if wanted.is_none_or(|other| other == id.as_ref()) => Some(id),
            Self::Array(t) | Self::Sequence(t) => t.find_formal(seen, wanted),
            Self::Cluster(c) => c.actuals.iter().find_map(|a| a.find_formal(seen, wanted)),
            Self::Record(f) | Self::Struct(f) | Self::Variant(f) | Self::Oneof(f) => {
                f.iter().find_map(|f| f.typ.find_formal(seen, wanted))
            }
            Self::Iterator(r) | Self::Procedure(r) => r
                .args
                .iter()
                .chain(&r.results)
                .chain(r.signals.iter().flat_map(|s| &s.types))
                .find_map(|t| t.find_formal(seen, wanted)),
            _ => None,
        }
    }
}
