//! Operations promised by a type parameter's `where` clause (CLU §13.4).

use super::analyzer::{lookup_builtin, Analyzer, Binding};
use super::const_eval::Evaluator;
use super::error::SemanticError::{self, InvalidActuals};
use super::instance::{substitute, Actual, Arguments};
use super::sem_tree::{FormalId, Parameter, TypeSpec};
use crate::parser::ast;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub formal: Arc<FormalId>,
    pub name: String,
    pub actuals: Vec<Actual>,
    pub typ: TypeSpec,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TypeSet {
    pub(super) binder: Parameter,
    pub(super) requirements: Vec<Requirement>,
    pub(super) checks: Vec<ast::Spanned<Check>>,
}

fn add_requirement(
    inherited: &[Requirement],
    result: &mut Vec<Requirement>,
    req: Requirement,
) -> Result<(), SemanticError> {
    if let Some(prev) = inherited
        .iter()
        .chain(result.iter())
        .find(|r| r.formal == req.formal && r.name == req.name && r.actuals == req.actuals)
    {
        if prev.typ != req.typ {
            return Err(InvalidActuals(format!(
                "conflicting signatures for '{}${}': {} and {}",
                req.formal.name, req.name, prev.typ, req.typ
            )));
        }
    } else {
        result.push(req);
    }
    Ok(())
}

pub(super) type Bindings<'a> = &'a [(&'a Parameter, &'a Actual)];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Check {
    name: String,
    bindings: Vec<(Parameter, Actual)>,
    path: String,
}

impl Check {
    pub(super) fn new(name: &str, bindings: Bindings<'_>, path: String) -> Self {
        Self {
            name: name.into(),
            bindings: bindings
                .iter()
                .map(|&(p, a)| (p.clone(), a.clone()))
                .collect(),
            path,
        }
    }
}

impl Analyzer<'_> {
    pub(super) fn resolve_requirements(
        &self,
        restrictions: &[ast::Restriction],
        inherited: &[Requirement],
    ) -> Result<Vec<Requirement>, SemanticError> {
        let mut result = vec![];
        for restriction in restrictions {
            let parameter = &restriction.parameter;
            let formal = match self.lookup(&parameter.node) {
                Some(Binding::Type(TypeSpec::Parameter(id))) if id.name == parameter.node => id,
                _ => {
                    return Err(InvalidActuals(format!(
                        "'{}' in a where clause must be a type parameter",
                        parameter.node
                    ))
                    .at(parameter.span))
                }
            };
            let evaluator = Evaluator::new(self);
            let (set, span) = match &restriction.kind {
                ast::RestrictionKind::Has(decls) => {
                    self.resolve_declarations(
                        &evaluator,
                        self.interface_cluster(),
                        formal,
                        decls,
                        inherited,
                        &mut result,
                    )?;
                    continue;
                }
                ast::RestrictionKind::InLiteral(set) => (
                    evaluator.type_set(set, self.interface_cluster())?,
                    set.binder.span,
                ),
                ast::RestrictionKind::InNamed(name) => match self.lookup(&name.node) {
                    Some(Binding::TypeSet(set)) => (set.clone(), name.span),
                    Some(_) => {
                        return Err(InvalidActuals(format!("'{}' is not a type set", name.node))
                            .at(name.span))
                    }
                    None => {
                        return Err(InvalidActuals(format!("unknown type set '{}'", name.node))
                            .at(name.span))
                    }
                },
            };
            let actual = Actual::Type(TypeSpec::Parameter(formal.clone()));
            let binding = [(&set.binder, &actual)];
            for check in &set.checks {
                let use_span = match restriction.kind {
                    ast::RestrictionKind::InNamed(_) => span,
                    _ => check.span,
                };
                let mut args = check.node.bindings.clone();
                for (_, arg) in &mut args {
                    if let Actual::Type(t) = arg {
                        *t = substitute(t, &binding);
                    }
                }
                let bindings: Vec<_> = args.iter().map(|(p, a)| (p, a)).collect();
                self.check_requirements(&check.node.name, &bindings)
                    .map_err(|e| e.at(use_span))?;
            }
            for req in &set.requirements {
                // Only using a set in an interface can make a cluster restrict itself.
                if matches!(restriction.kind, ast::RestrictionKind::InNamed(_)) {
                    for arg in &req.actuals {
                        self.check_operation_argument(arg, self.interface_cluster())
                            .map_err(|e| e.at(span))?;
                    }
                }
                add_requirement(
                    inherited,
                    &mut result,
                    Requirement {
                        formal: formal.clone(),
                        typ: substitute(&req.typ, &binding),
                        ..req.clone()
                    },
                )
                .map_err(|e| e.at(span))?;
            }
        }
        Ok(result)
    }

    pub(super) fn resolve_declarations(
        &self,
        evaluator: &Evaluator,
        owner: Option<&str>,
        formal: &Arc<FormalId>,
        declarations: &[ast::OperationDecl],
        inherited: &[Requirement],
        result: &mut Vec<Requirement>,
    ) -> Result<(), SemanticError> {
        for declaration in declarations {
            let span = declaration.operations.first().and_then(|op| op.name.span);
            let typ = evaluator
                .typespec(&declaration.typ)
                .map_err(|e| e.at(span))?;
            if !matches!(typ, TypeSpec::Procedure(_) | TypeSpec::Iterator(_)) {
                return Err(InvalidActuals(format!(
                    "expected a routine type in where clause, got {typ}"
                ))
                .at(span));
            }
            for op in &declaration.operations {
                let actuals = evaluator.operation_arguments(&op.arguments)?;
                for (actual, arg) in actuals.iter().zip(&op.arguments) {
                    self.check_operation_argument(actual, owner)
                        .map_err(|e| e.at(arg.span))?;
                }
                add_requirement(
                    inherited,
                    result,
                    Requirement {
                        formal: formal.clone(),
                        name: op.name.node.clone(),
                        actuals,
                        typ: typ.clone(),
                    },
                )
                .map_err(|e| e.at(op.name.span))?;
            }
        }
        Ok(())
    }

    fn interface_cluster(&self) -> Option<&str> {
        self.cur_cluster_name().filter(|c| {
            self.signature_scope == *c
                || self
                    .signature_scope
                    .split_once('$')
                    .is_some_and(|(_, op)| self.exported_operation(c, op).is_ok())
        })
    }

    // §13.4 forbids type parameters in operation names. A cluster's public
    // operation names also cannot depend on the cluster, even indirectly.
    fn check_operation_argument(
        &self,
        arg: &Actual,
        owner: Option<&str>,
    ) -> Result<(), SemanticError> {
        let Actual::Type(typ) = arg else {
            return Ok(());
        };
        let mut work = vec![typ];
        let mut seen = std::collections::HashSet::new();
        let mut clusters = std::collections::HashSet::new();
        while let Some(t) = work.pop() {
            if t.shared_node().is_some_and(|key| !seen.insert(key)) {
                continue;
            }
            match t {
                TypeSpec::Parameter(id) => {
                    return Err(InvalidActuals(format!(
                        "operation name cannot depend on type parameter '{}'",
                        id.name
                    )))
                }
                TypeSpec::Cluster(c) => {
                    work.extend(c.actuals.iter().filter_map(Actual::as_type));
                    if owner.is_none() || !clusters.insert(&c.name) {
                        continue;
                    }
                    if owner == Some(c.name.as_str()) {
                        return Err(InvalidActuals(format!(
                            "cluster '{}' restricts itself through an operation name",
                            c.name
                        )));
                    }
                    let exported = self
                        .lib
                        .cluster(&c.name)
                        .into_iter()
                        .flatten()
                        .filter(|(_, op)| op.exported)
                        .map(|(name, _)| format!("{}${name}", c.name));
                    for key in std::iter::once(c.name.clone()).chain(exported) {
                        if let Some(reqs) = self.lib.requirements.get(&key) {
                            work.extend(
                                reqs.iter()
                                    .flat_map(|r| &r.actuals)
                                    .filter_map(Actual::as_type),
                            );
                        }
                    }
                }
                TypeSpec::Array(t) | TypeSpec::Sequence(t) => work.push(t),
                TypeSpec::Record(f)
                | TypeSpec::Struct(f)
                | TypeSpec::Variant(f)
                | TypeSpec::Oneof(f) => work.extend(f.iter().map(|field| &field.typ)),
                TypeSpec::Iterator(r) | TypeSpec::Procedure(r) => work.extend(
                    r.args
                        .iter()
                        .chain(&r.results)
                        .chain(r.signals.iter().flat_map(|s| &s.types)),
                ),
                _ => {}
            }
        }
        Ok(())
    }

    // The cluster's slots are a stable prefix, including in its own initializers.
    pub(super) fn requirements(&self, name: &str) -> impl Iterator<Item = &Requirement> {
        name.split_once('$')
            .and_then(|(c, _)| self.lib.requirements.get(c))
            .into_iter()
            .chain(self.lib.requirements.get(name))
            .flatten()
    }

    pub(super) fn required_operation(
        &self,
        id: &FormalId,
        name: &str,
        actuals: &[Actual],
    ) -> Result<(usize, &Requirement), SemanticError> {
        self.requirements(&self.signature_scope)
            .enumerate()
            .find(|(_, r)| *r.formal == *id && r.name == name && r.actuals == actuals)
            .ok_or_else(|| SemanticError::UnknownOperation {
                typ: id.name.clone(),
                name: format!("{name}{}", Arguments(actuals)),
            })
    }

    pub(super) fn check_requirements(
        &self,
        name: &str,
        bindings: Bindings<'_>,
    ) -> Result<(), SemanticError> {
        // Revisit headings after registration, when even later modules have signatures.
        if self.defers_constants() || !self.lib.requirements.contains_key(name) {
            return Ok(());
        }

        // Selecting a cluster operation can add more requirements. Keep these
        // on a worklist so long chains don't grow the compiler's call stack.
        let mut pending = vec![Check::new(name, bindings, String::new())];
        let mut seen = vec![];
        while let Some(check) = pending.pop() {
            let key = (check.name, check.bindings);
            if seen.contains(&key) {
                continue;
            }
            let (name, parameters) = &key;
            let bindings: Vec<_> = parameters.iter().map(|(p, a)| (p, a)).collect();
            for req in &self.lib.requirements[name] {
                let bound = |id: &FormalId| {
                    bindings
                        .iter()
                        .find(|(p, _)| p.id().as_ref() == id)
                        .map(|(_, a)| *a)
                        .ok_or(SemanticError::InvalidState)
                };
                let Actual::Type(owner) = bound(&req.formal)? else {
                    return Err(SemanticError::InvalidState);
                };
                let actuals = req
                    .actuals
                    .iter()
                    .map(|arg| match arg {
                        Actual::Parameter(id) => bound(id).cloned(),
                        Actual::Type(t) => Ok(Actual::Type(substitute(t, &bindings))),
                        _ => Ok(arg.clone()),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let want = substitute(&req.typ, &bindings);
                let label = format!(
                    "{}'{name}' requires '{owner}${}{}'",
                    check.path,
                    req.name,
                    Arguments(&actuals)
                );
                let got = self
                    .operation_type(owner, &req.name, &actuals, |op, args| {
                        pending.push(Check::new(op, args, format!("{label}: ")));
                    })
                    .map_err(|e| InvalidActuals(format!("{label}: {e}")))?;
                if got != want {
                    return Err(InvalidActuals(format!(
                        "{label} with type {want}, got {got}"
                    )));
                }
            }
            seen.push(key);
        }
        Ok(())
    }

    fn matches_parameter(&self, param: &Parameter, actual: &Actual) -> bool {
        let Parameter::Constant(_, want) = param else {
            return matches!(actual, Actual::Type(_));
        };
        match actual {
            Actual::Type(_) => false,
            Actual::Parameter(id) => self
                .parameters(&id.owner)
                .iter()
                .any(|p| matches!(p, Parameter::Constant(other, t) if other == id && t == want)),
            Actual::Int(_) => *want == TypeSpec::Int,
            Actual::Bool(_) => *want == TypeSpec::Bool,
            Actual::Real(_) => *want == TypeSpec::Real,
            Actual::String(_) => *want == TypeSpec::String,
            Actual::Char(_) => *want == TypeSpec::Char,
            Actual::Null => *want == TypeSpec::Null,
        }
    }

    fn operation_type(
        &self,
        owner: &TypeSpec,
        name: &str,
        actuals: &[Actual],
        require: impl FnOnce(&str, Bindings<'_>),
    ) -> Result<TypeSpec, SemanticError> {
        match owner {
            TypeSpec::Parameter(id) => {
                Ok(self.required_operation(id, name, actuals)?.1.typ.clone())
            }
            TypeSpec::Cluster(c) => {
                let op = self.exported_operation(&c.name, name)?;
                let qualified = format!("{}${name}", c.name);
                let params = self.parameters(&qualified);
                super::instance::check_parameter_count(&qualified, params.len(), actuals.len())?;
                for (p, a) in params.iter().zip(actuals) {
                    if !self.matches_parameter(p, a) {
                        return Err(InvalidActuals(format!(
                            "wrong kind of argument for parameter '{}'",
                            p.id().name
                        )));
                    }
                }
                let bindings: Vec<_> = self
                    .parameters(&c.name)
                    .iter()
                    .zip(&c.actuals)
                    .chain(params.iter().zip(actuals))
                    .collect();
                if self.lib.requirements.contains_key(&qualified) {
                    require(&qualified, &bindings);
                }
                Ok(substitute(&op.signature.value_type(), &bindings))
            }
            _ => Ok(lookup_builtin(owner, name, actuals.len())?.value_type()),
        }
    }

    pub(super) fn fingerprint(&self, name: &str, bindings: Bindings<'_>, typ: &TypeSpec) -> u64 {
        let formals: Vec<_> = bindings.iter().map(|(p, _)| *p).collect();
        let required: Vec<_> = self.requirements(name).cloned().collect();
        super::fingerprint::routine(name, &formals, typ, &required)
    }
}

#[derive(Clone, PartialEq, Default)]
pub struct Parameters {
    pub formals: Vec<Parameter>,
    pub required: Vec<Requirement>,
}

impl std::ops::Deref for Parameters {
    type Target = [Parameter];
    fn deref(&self) -> &Self::Target {
        &self.formals
    }
}

impl std::fmt::Debug for Parameters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.required.is_empty() {
            return self.formals.fmt(f);
        }
        f.debug_struct("Parameters")
            .field("formals", &self.formals)
            .field("required", &self.required)
            .finish()
    }
}
