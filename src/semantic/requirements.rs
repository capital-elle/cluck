//! Operations promised by a type parameter's `where` clause (CLU §13.4).

use super::analyzer::{Analyzer, Binding};
use super::builtins::{self, ResolvedOp};
use super::const_eval::{Callee, Evaluator};
use super::error::SemanticError::{self, InvalidActuals};
use super::instance::{substitute, Actual, Arguments, Instance};
use super::sem_tree::{ExceptionSpec, FormalId, Parameter, RoutineType, TypeSpec};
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

/// Find the operation `id$name[actuals]` among `requirements`, with its slot.
pub(super) fn find_requirement<'r>(
    requirements: impl Iterator<Item = &'r Requirement>,
    id: &FormalId,
    name: &str,
    actuals: &[Actual],
) -> Result<(usize, &'r Requirement), SemanticError> {
    requirements
        .enumerate()
        .find(|(_, r)| *r.formal == *id && r.name == name && r.actuals == actuals)
        .ok_or_else(|| SemanticError::UnknownOperation {
            typ: id.name.clone(),
            name: format!("{name}{}", Arguments(actuals)),
        })
}

pub(super) type Bindings<'a> = &'a [(&'a Parameter, &'a Actual)];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Check {
    pub(super) name: String,
    bindings: Vec<(Parameter, Actual)>,
}

impl Check {
    pub(super) fn new(name: &str, bindings: Bindings<'_>) -> Self {
        Self {
            name: name.into(),
            bindings: bindings
                .iter()
                .map(|&(p, a)| (p.clone(), a.clone()))
                .collect(),
        }
    }

    pub(super) fn bindings(&self) -> Vec<(&Parameter, &Actual)> {
        self.bindings.iter().map(|(p, a)| (p, a)).collect()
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
                self.check_requirements(None, &check.node.name, &bindings)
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

    // The cluster's slots are a stable prefix, including in its own initializers.
    pub(super) fn requirements(&self, name: &str) -> impl Iterator<Item = &Requirement> + use<'_> {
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
        find_requirement(self.requirements(&self.signature_scope), id, name, actuals)
    }

    /// Resolve what routine `name` requires of `bindings`. With an `evaluator`, a type set's
    /// binder has the operations its set declares.
    pub(super) fn check_requirements(
        &self,
        evaluator: Option<&Evaluator>,
        name: &str,
        bindings: Bindings<'_>,
    ) -> Result<Operations, SemanticError> {
        if self.defers_constants() {
            return Ok(Operations::default());
        }
        self.resolve_operations(evaluator, self.needs(name, bindings)?)
    }

    fn needs(&self, name: &str, bindings: Bindings<'_>) -> Result<Vec<Need>, SemanticError> {
        let bound = |id: &FormalId| {
            bindings
                .iter()
                .find(|(p, _)| p.id().as_ref() == id)
                .map(|(_, a)| *a)
                .ok_or(SemanticError::InvalidState)
        };
        self.requirements(name)
            .map(|req| {
                let Actual::Type(owner) = bound(&req.formal)? else {
                    return Err(SemanticError::InvalidState);
                };
                let actuals = req
                    .actuals
                    .iter()
                    .map(|arg| match arg {
                        Actual::Parameter(id) => bound(id).cloned(),
                        Actual::Type(t) => Ok(Actual::Type(substitute(t, bindings))),
                        _ => Ok(arg.clone()),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Need {
                    source: format!("'{name}'"),
                    owner: owner.clone(),
                    name: req.name.clone(),
                    actuals,
                    want: substitute(&req.typ, bindings),
                })
            })
            .collect()
    }

    pub(super) fn builtin_value(
        &self,
        evaluator: &Evaluator,
        owner: &TypeSpec,
        name: &str,
        count: usize,
    ) -> Result<ResolvedOp, SemanticError> {
        let mut op = builtin_signature(owner, name, count)?;
        if let Some(required) = builtins::required_component_op(op.op()) {
            let operations =
                self.resolve_operations(Some(evaluator), components(owner, required))?;
            self.record_operations(&operations);
            op.operations = Some(Arc::new(operations));
        }
        Ok(op)
    }

    /// A routine value refers to every operation its type parameters or components require, even
    /// if code generation never builds the value.
    pub(super) fn record_operations(&self, operations: &Operations) {
        for record in &operations.records {
            if let Source::Compiled { name, .. } = &record.source {
                if let Some((cluster, operation)) = name.split_once('$') {
                    self.record_routine(Callee::operation(cluster, operation));
                }
            }
        }
    }

    // Keep the worklist flat. A field list can be shared by many equates,
    // and a long chain of operation requirements must not grow the Rust stack.
    fn resolve_operations(
        &self,
        evaluator: Option<&Evaluator>,
        needs: Vec<Need>,
    ) -> Result<Operations, SemanticError> {
        let mut result = Operations::default();
        let mut pending = vec![(None::<usize>, String::new(), needs)];
        let mut seen = vec![];
        while let Some((parent, path, needs)) = pending.pop() {
            let mut slots = vec![];
            for need in needs {
                let label = format!(
                    "{path}{} requires '{}${}{}'",
                    need.source,
                    need.owner,
                    need.name,
                    Arguments(&need.actuals)
                );
                // Substitution can allocate equal types separately. Share their records
                // by value, including operation arguments, while keeping every slot.
                let key = (need.name.clone(), need.owner.clone(), need.actuals.clone());
                let index = if let Some(i) = seen.iter().position(|(k, _)| *k == key) {
                    i
                } else {
                    let (source, got, children) = self
                        .resolve_operation(evaluator, &need)
                        .map_err(|e| InvalidActuals(format!("{label}: {e}")))?;
                    let index = result.records.len();
                    result.records.push(Record {
                        source,
                        slots: vec![],
                    });
                    if !children.is_empty() {
                        pending.push((Some(index), format!("{label}: "), children));
                    }
                    seen.push((key, got));
                    index
                };
                let got = &seen[index].1;
                if *got != need.want {
                    return Err(InvalidActuals(format!(
                        "{label} with type {}, got {got}",
                        need.want
                    )));
                }
                slots.push(index);
            }
            if let Some(index) = parent {
                result.records[index].slots = slots;
            } else {
                result.slots = slots;
            }
        }
        Ok(result)
    }

    fn resolve_operation(
        &self,
        evaluator: Option<&Evaluator>,
        need: &Need,
    ) -> Result<(Source, TypeSpec, Vec<Need>), SemanticError> {
        let Need {
            owner,
            name,
            actuals,
            ..
        } = need;
        match owner {
            TypeSpec::Parameter(id) => {
                let (slot, r) = match evaluator {
                    Some(evaluator) => evaluator.required_operation(id, name, actuals)?,
                    None => self.required_operation(id, name, actuals)?,
                };
                Ok((Source::Forward(slot), r.typ.clone(), vec![]))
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
                let typ = op.signature.value_type();
                if bindings.is_empty() {
                    // Generic requirements can reference this record without a routine prototype.
                    let iterator = matches!(typ, TypeSpec::Iterator(_));
                    return Ok((
                        Source::Compiled {
                            fingerprint: super::fingerprint::routine(&qualified, &[], &typ, &[]),
                            name: qualified,
                            iterator,
                        },
                        typ,
                        vec![],
                    ));
                }
                let children = self.needs(&qualified, &bindings)?;
                let fingerprint = self.fingerprint(&qualified, &bindings, &typ);
                let instance = Instance {
                    fingerprint,
                    name: qualified,
                    enclosing: (!c.actuals.is_empty()).then(|| c.clone()),
                    actuals: actuals.clone(),
                    operations: Operations::default(),
                };
                Ok((
                    Source::Generic(instance),
                    substitute(&typ, &bindings),
                    children,
                ))
            }
            _ => {
                let op = builtin_signature(owner, name, actuals.len())?;
                let children = builtins::required_component_op(op.op())
                    .map(|required| components(owner, required))
                    .unwrap_or_default();
                let typ = op.value_type();
                Ok((Source::Builtin(op), typ, children))
            }
        }
    }

    pub(super) fn fingerprint(&self, name: &str, bindings: Bindings<'_>, typ: &TypeSpec) -> u64 {
        let formals: Vec<_> = bindings.iter().map(|(p, _)| *p).collect();
        let required: Vec<_> = self.requirements(name).cloned().collect();
        super::fingerprint::routine(name, &formals, typ, &required)
    }
}

fn builtin_signature(
    owner: &TypeSpec,
    name: &str,
    count: usize,
) -> Result<ResolvedOp, SemanticError> {
    let op = builtins::signature(owner, name).ok_or_else(|| SemanticError::UnknownOperation {
        typ: owner.to_string(),
        name: name.into(),
    })?;
    if count != 0 {
        return Err(SemanticError::OperationTakesNoParameters {
            typ: owner.to_string(),
            name: name.into(),
        });
    }
    Ok(op)
}

fn components(owner: &TypeSpec, name: &str) -> Vec<Need> {
    let need = |t: &TypeSpec, source| {
        let not_possible = || ExceptionSpec {
            name: "not_possible".into(),
            types: vec![TypeSpec::String],
        };
        let (args, results, signals) = match name {
            "encode" => (
                vec![t.clone(), TypeSpec::Istream],
                vec![],
                vec![not_possible()],
            ),
            "decode" => (
                vec![TypeSpec::Istream],
                vec![t.clone()],
                vec![
                    ExceptionSpec {
                        name: "end_of_file".into(),
                        types: vec![],
                    },
                    not_possible(),
                ],
            ),
            "copy" => (vec![t.clone()], vec![t.clone()], vec![]),
            _ => (vec![t.clone(), t.clone()], vec![TypeSpec::Bool], vec![]),
        };
        Need {
            source,
            owner: t.clone(),
            name: name.into(),
            actuals: vec![],
            want: TypeSpec::Procedure(Arc::new(RoutineType {
                args,
                results,
                signals,
            })),
        }
    };
    match owner {
        TypeSpec::Array(t) | TypeSpec::Sequence(t) => vec![need(t, "element".into())],
        _ => owner
            .fields()
            .unwrap()
            .iter()
            .map(|f| need(&f.typ, format!("field '{}'", f.name)))
            .collect(),
    }
}

struct Need {
    source: String,
    owner: TypeSpec,
    name: String,
    actuals: Vec<Actual>,
    want: TypeSpec,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Operations {
    /// Indices into records, in the order the receiving routine expects.
    pub slots: Vec<usize>,
    pub records: Vec<Record>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Record {
    /// A component can itself require other entries from the same records list.
    pub source: Source,
    pub slots: Vec<usize>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    Forward(usize),
    Compiled {
        name: String,
        iterator: bool,
        fingerprint: u64,
    },
    Generic(Instance),
    Builtin(ResolvedOp),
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
