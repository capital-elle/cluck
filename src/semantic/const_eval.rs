//! Evaluate the constants that equates bind (CLU §8.3): types and constant expressions.
//!
//! Every use of an equated name is replaced by its value or type, so equates never reach code
//! generation. The operations follow the manual's Appendix II and match what code generation
//! emits for the same operations at run time: a condition that would signal at run time is a
//! compile-time error here.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::lex::{CluChar, CluString, SourceSpan};
use crate::parser::ast;

use super::analyzer::{self, Analyzer, Binding};
use super::builtins::{
    self, BoolOp, BuiltinType, CharOp, ComponentOp, HelperOp, Implementation, InlineOp, IntOp,
    NullOp, RealOp, ResolvedOp, UnionOp,
};
use super::error::SemanticError;
use super::instance::{Actual, ClusterType, Instance};
use super::requirements::{Bindings, Check, Requirement, TypeSet};
use super::sem_tree::{
    Expression, FieldInit, FormalId, LinkTarget, Primary, RoutineType, TypeSpec, TypedExpression,
};

/// The value of a constant expression.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstValue {
    Parameter(Arc<FormalId>, TypeSpec),
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Char(CluChar),
    String(CluString),
    /// The type is kept so that an empty sequence still has one. Elements are shared, since
    /// every reference to an equate copies its value.
    Sequence {
        elem_type: TypeSpec,
        elems: Arc<[ConstValue]>,
    },
    Oneof {
        constructor: Arc<ResolvedOp>,
        payload: Arc<ConstValue>,
    },
    /// Components are in the canonical field order of `typ`, a struct type.
    Struct {
        typ: TypeSpec,
        fields: Arc<[ConstValue]>,
    },
    /// A value of another type assigned to an `any` (§9.1), such as an element of
    /// `sequence[any]$[3]`.
    Any(Arc<ConstValue>),
    /// A routine named as a value (§8.3.2, §10.3).
    Routine {
        typ: TypeSpec,
        routine: RoutineName,
    },
}

/// A top-level routine or cluster operation resolved for a call or a saved value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Callee {
    /// The CLU name of the top-level routine or cluster.
    pub(super) abstraction: String,
    /// The operation name for a cluster routine.
    pub(super) operation: Option<String>,
    pub(super) target: LinkTarget,
}

impl Callee {
    pub(super) fn top_level(name: &str, target: LinkTarget) -> Self {
        Self {
            abstraction: name.into(),
            operation: None,
            target,
        }
    }

    pub(super) fn operation(cluster: &str, name: &str) -> Self {
        Self {
            abstraction: cluster.into(),
            operation: Some(name.into()),
            target: LinkTarget::Compiled,
        }
    }

    /// The semantic tree and codegen use this key to identify the same routine.
    /// Runtime symbols contain uppercase letters, while CLU identifiers are lowercase.
    pub(super) fn key(&self) -> String {
        match (&self.operation, self.target) {
            (Some(operation), _) => format!("{}${operation}", self.abstraction),
            (None, LinkTarget::Runtime(symbol)) => symbol.to_owned(),
            (None, LinkTarget::Compiled) => self.abstraction.clone(),
        }
    }
}

/// The routine named by a constant.
#[derive(Debug, Clone, PartialEq)]
pub enum RoutineName {
    Named(Callee),
    Instance(Arc<Instance>),
    Required(Arc<FormalId>, usize),
    Builtin(Arc<ResolvedOp>),
    /// `force[type_spec]` (§10.11).
    Force(TypeSpec),
}

impl ConstValue {
    pub(super) fn force(target: TypeSpec) -> Self {
        ConstValue::Routine {
            typ: TypeSpec::force(target.clone()),
            routine: RoutineName::Force(target),
        }
    }

    pub fn typ(&self) -> TypeSpec {
        match self {
            ConstValue::Parameter(_, typ)
            | ConstValue::Routine { typ, .. }
            | ConstValue::Struct { typ, .. } => typ.clone(),
            ConstValue::Oneof { constructor, .. } => constructor.owner().clone(),
            ConstValue::Any(_) => TypeSpec::Any,
            ConstValue::Null => TypeSpec::Null,
            ConstValue::Bool(_) => TypeSpec::Bool,
            ConstValue::Int(_) => TypeSpec::Int,
            ConstValue::Real(_) => TypeSpec::Real,
            ConstValue::Char(_) => TypeSpec::Char,
            ConstValue::String(_) => TypeSpec::String,
            ConstValue::Sequence { elem_type, .. } => {
                TypeSpec::Sequence(Arc::new(elem_type.clone()))
            }
        }
    }

    pub fn to_expression(&self) -> TypedExpression {
        let primary = match self {
            ConstValue::Any(value) => return value.to_expression().into_any(),
            ConstValue::Parameter(id, _) => Primary::Parameter(id.clone()),
            ConstValue::Routine { routine, .. } => match routine {
                RoutineName::Named(callee) => Primary::RoutineRef(callee.key()),
                RoutineName::Required(_, slot) => Primary::Required(*slot),
                RoutineName::Instance(i) => Primary::Instance(i.clone()),
                RoutineName::Builtin(op) => Primary::BuiltinRef(op.as_ref().clone()),
                RoutineName::Force(target) => Primary::Force(target.clone()),
            },
            ConstValue::Oneof {
                constructor,
                payload,
            } => Primary::BuiltinCall {
                op: constructor.as_ref().clone(),
                args: vec![payload.to_expression()],
            },
            ConstValue::Null => Primary::Nil,
            ConstValue::Bool(b) => Primary::BoolLiteral(*b),
            ConstValue::Int(i) => Primary::IntLiteral(*i),
            ConstValue::Real(r) => Primary::RealLiteral(*r),
            ConstValue::Char(c) => Primary::CharLiteral(*c),
            ConstValue::String(s) => Primary::StringLiteral(s.clone()),
            ConstValue::Sequence { elem_type, elems } => Primary::SequenceConstructor {
                elem_type: elem_type.clone(),
                vals: elems.iter().map(ConstValue::to_expression).collect(),
            },
            ConstValue::Struct { typ, fields } => Primary::FieldConstructor {
                typ: typ.clone(),
                fields: fields
                    .iter()
                    .enumerate()
                    .map(|(index, value)| FieldInit {
                        indices: vec![index],
                        value: value.to_expression(),
                    })
                    .collect(),
            },
        };
        TypedExpression {
            typ: self.typ(),
            exp: Expression::Primary(primary),
        }
    }
}

/// What an equate binds its name to.
#[derive(Debug, Clone, PartialEq)]
pub enum EquateValue {
    Constant(ConstValue),
    Type(TypeSpec),
    TypeSet(Arc<TypeSet>),
    /// An equate left unevaluated during registration, possibly an unresolved name.
    Deferred(String),
}

/// Returns `true` for the built-in types whose values can be constants.
pub fn is_constant_type(typ: &TypeSpec) -> bool {
    matches!(
        typ,
        TypeSpec::Null
            | TypeSpec::Bool
            | TypeSpec::Int
            | TypeSpec::Real
            | TypeSpec::Char
            | TypeSpec::String
            | TypeSpec::Any
            | TypeSpec::Sequence(_)
            | TypeSpec::Oneof(_)
            | TypeSpec::Struct(_)
            | TypeSpec::Procedure(_)
            | TypeSpec::Iterator(_)
    )
}

/// Check the names in an equate group and evaluate every equate, returning them in source order.
///
/// Equates in a group may refer to each other in any order. Every cycle is reported before any
/// equate is evaluated, so an error in a skipped operand can't hide one. The ordering and the
/// evaluation are both iterative across equates, so a long chain of forward references can't
/// overflow the stack.
pub(super) fn evaluate_equates(
    analyzer: &Analyzer,
    equates: &[ast::SpannedEquate],
) -> Result<Vec<(String, EquateValue)>, SemanticError> {
    evaluate_group(analyzer, equates, analyzer.cur_cluster_name())
}

/// Evaluate an equate group in which routine names bound in scope are routines of `cluster`, if
/// there is one.
fn evaluate_group(
    analyzer: &Analyzer,
    equates: &[ast::SpannedEquate],
    cluster: Option<&str>,
) -> Result<Vec<(String, EquateValue)>, SemanticError> {
    let mut evaluator = Evaluator::new(analyzer);
    evaluator.cluster = cluster;
    evaluator.evaluate_group(equates)?;
    equates
        .iter()
        .zip(evaluator.values)
        .map(|(equate, value)| {
            let value = value.ok_or(SemanticError::InvalidState)?;
            Ok((equate.node.name.clone(), value))
        })
        .collect()
}

/// The name a cluster's `rep` has in its equate group. `rep` is a reserved word, so no equate can
/// have this name.
const REP: &str = "rep";

/// Evaluate the equates and rep of cluster `name`, which form one group (CLU §8.3, §13.3), so
/// either may refer to the other. Returns the rep and the equates in source order.
pub(super) fn evaluate_cluster_equates(
    analyzer: &Analyzer,
    name: &str,
    rep: &ast::Spanned<ast::TypeSpec>,
    equates: &[ast::SpannedEquate],
) -> Result<(TypeSpec, Vec<(String, EquateValue)>), SemanticError> {
    let rep_equate = ast::Equate {
        name: REP.to_owned(),
        value: ast::Constant::Type(rep.node.clone()),
    };
    let group: Vec<_> = equates
        .iter()
        .cloned()
        .chain([ast::Spanned::new(rep_equate, rep.span)])
        .collect();
    let mut values = evaluate_group(analyzer, &group, Some(name))?;
    match values.pop() {
        Some((_, EquateValue::Type(rep))) => Ok((rep, values)),
        _ => Err(SemanticError::InvalidState),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visit {
    Unvisited,
    Visiting,
    Visited,
}

/// Finds the node that a name in an equate group refers to, if any.
type Names<'n> = dyn Fn(&str) -> Option<usize> + 'n;

/// The key under which a type set's group indexes selections of the binder's operations, such
/// as `s$f`. No equate can have this name, since `$` cannot appear in an identifier.
fn operations_key(binder: &str) -> String {
    format!("{binder}$")
}

/// The operations keys of the equates whose value mentions a name with one, such as `a` in
/// `a = s` or `at` in `at = array[s]`, so that `a$f` and `at$copy` also select or require an
/// operation of the binder.
fn aliases(
    binder: Option<&str>,
    equates: &[ast::SpannedEquate],
    index: &Names<'_>,
) -> HashMap<String, usize> {
    let mut seen: HashSet<_> = binder.into_iter().collect();
    let duplicates: HashSet<_> = equates
        .iter()
        .map(|equate| equate.node.name.as_str())
        .filter(|name| !seen.insert(*name))
        .collect();
    // A duplicate name, or one that repeats the binder, aliases nothing, so that evaluating the
    // group reports the duplicate.
    let local: HashMap<&str, usize> = equates
        .iter()
        .enumerate()
        .filter(|(_, equate)| !duplicates.contains(equate.node.name.as_str()))
        .map(|(i, equate)| (equate.node.name.as_str(), i))
        .collect();
    let mut node = vec![None; equates.len()];
    let mut users = vec![vec![]; equates.len()];
    for &i in local.values() {
        let mut direct = None;
        constant_names(&equates[i].node.value, &mut |name| match local.get(name) {
            Some(&j) => users[j].push(i),
            None => direct = direct.or_else(|| index(&operations_key(name))),
        });
        node[i] = direct;
    }
    let mut work: Vec<_> = (0..equates.len()).filter(|&i| node[i].is_some()).collect();
    while let Some(j) = work.pop() {
        for &i in &users[j] {
            if node[i].is_none() {
                node[i] = node[j];
                work.push(i);
            }
        }
    }
    local
        .into_iter()
        .filter_map(|(name, i)| Some((operations_key(name), node[i]?)))
        .collect()
}

/// Order the equates so that each comes after every equate in the group that it refers to,
/// reporting the first reference that closes a cycle. Also returns which equates are needed,
/// given the ones `is_needed` names.
///
/// A type set's `declarations` are one more node, `equates.len()`, which the binder's
/// operations keys map to. Selecting one of the binder's operations depends on every equate
/// that the declarations refer to.
fn dependency_order(
    equates: &[ast::SpannedEquate],
    declarations: Option<&[ast::OperationDecl]>,
    index: &Names<'_>,
    is_needed: impl Fn(&str) -> bool,
) -> Result<(Vec<usize>, Vec<bool>), SemanticError> {
    let mut references: Vec<_> = equates
        .iter()
        .map(|equate| {
            let mut found = vec![];
            collect_constant(&equate.node.value, equate.span, index, &mut found);
            found
        })
        .collect();
    if let Some(declarations) = declarations {
        let mut found = vec![];
        collect_declarations(declarations, None, index, &mut found);
        // Selecting an operation in a declaration finds it undeclared, as in a where clause.
        found.retain(|&(target, _)| target != equates.len());
        references.push(found);
    }
    let name = |node: usize, target: usize| {
        let cycle = if target < equates.len() { target } else { node };
        equates[cycle].node.name.clone()
    };
    let mut visits = vec![Visit::Unvisited; references.len()];
    let mut order = Vec::with_capacity(references.len());
    let mut stack: Vec<(usize, usize)> = vec![];
    // A nested set checks its routines as it is evaluated, and they can require the binder's
    // operations. Visiting the declarations first resolves them before any set they don't name.
    for root in (equates.len()..references.len()).chain(0..equates.len()) {
        if visits[root] != Visit::Unvisited {
            continue;
        }
        visits[root] = Visit::Visiting;
        stack.push((root, 0));
        while let Some((node, next)) = stack.last_mut() {
            let node = *node;
            let Some(&(target, span)) = references[node].get(*next) else {
                visits[node] = Visit::Visited;
                order.push(node);
                stack.pop();
                continue;
            };
            *next += 1;
            match visits[target] {
                Visit::Visiting => {
                    return Err(SemanticError::CyclicEquate(name(node, target)).at(span))
                }
                Visit::Unvisited => {
                    visits[target] = Visit::Visiting;
                    stack.push((target, 0));
                }
                Visit::Visited => {}
            }
        }
    }
    let mut needed: Vec<_> = equates.iter().map(|e| is_needed(&e.node.name)).collect();
    needed.resize(references.len(), false);
    for &i in order.iter().rev() {
        if needed[i] {
            for &(j, _) in &references[i] {
                needed[j] = true;
            }
        }
    }
    Ok((order, needed))
}

fn collect_declarations(
    declarations: &[ast::OperationDecl],
    span: Option<SourceSpan>,
    index: &Names<'_>,
    found: &mut Vec<(usize, Option<SourceSpan>)>,
) {
    for decl in declarations {
        let span = span.or_else(|| decl.operations.first().and_then(|op| op.name.span));
        collect_type_references(&decl.typ, span, index, found);
        for op in &decl.operations {
            for arg in &op.arguments {
                collect_constant(&arg.node, arg.span, index, found);
            }
        }
    }
}

fn collect_constant(
    value: &ast::Constant,
    span: Option<SourceSpan>,
    index: &Names<'_>,
    found: &mut Vec<(usize, Option<SourceSpan>)>,
) {
    match value {
        ast::Constant::TypeSet(set) => {
            // Only free names create dependencies on the enclosing group.
            let local: HashSet<_> = std::iter::once(&set.binder.node)
                .chain(set.equates.iter().map(|eq| &eq.node.name))
                .map(String::as_str)
                .collect();
            let outer = |name: &str| {
                let shadowed = local.contains(name.strip_suffix('$').unwrap_or(name));
                if shadowed {
                    None
                } else {
                    index(name)
                }
            };
            let aliases = aliases(Some(&set.binder.node), &set.equates, &outer);
            let inner = |name: &str| aliases.get(name).copied().or_else(|| outer(name));
            collect_declarations(&set.declarations, span, &inner, found);
            for eq in &set.equates {
                collect_constant(&eq.node.value, eq.span, &inner, found);
            }
        }
        ast::Constant::Type(t) => collect_type_references(t, span, index, found),
        ast::Constant::Expression(e) | ast::Constant::Bracketed(e) => {
            collect_references(e, index, found)
        }
        ast::Constant::Name(n) => {
            if let Some(i) = index(&n.node) {
                found.push((i, n.span));
            }
        }
    }
}

/// Collect the references to equates of the group, in source order. This includes skipped
/// `cand` and `cor` operands, the target and index of an element selection, the target of a
/// component selection, the type of a `T$op`, the target and arguments of an invocation, and the
/// type, low bound and elements of an array or sequence constructor, and the type and field
/// values of a record or struct constructor.
fn collect_references(
    exp: &ast::SpannedExpression,
    index: &Names<'_>,
    found: &mut Vec<(usize, Option<SourceSpan>)>,
) {
    let mut work = vec![exp];
    while let Some(exp) = work.pop() {
        match &exp.node {
            ast::Expression::Primary(primary) => {
                let mut primary = primary;
                loop {
                    match primary {
                        ast::Primary::Index { target, index } => {
                            work.push(index);
                            primary = target;
                        }
                        ast::Primary::FieldSelection { target, .. } => {
                            primary = target;
                        }
                        ast::Primary::Invocation { target, args } => {
                            work.extend(args.iter().rev());
                            primary = target;
                        }
                        _ => break,
                    }
                }
                match primary {
                    ast::Primary::Identifier(name) => {
                        if let Some(i) = index(name) {
                            found.push((i, exp.span));
                        }
                    }
                    ast::Primary::Instance(name, args) => {
                        if let Some(i) = index(name) {
                            found.push((i, exp.span));
                        }
                        for arg in args {
                            collect_constant(&arg.node, arg.span, index, found);
                        }
                    }
                    ast::Primary::TypeOperation {
                        typ, parameters, ..
                    } => {
                        // A built-in operation can require an operation of a component, as
                        // array[u]$copy requires u$copy, so any binder in the type counts.
                        type_names(typ, &mut |name| {
                            if let Some(i) = index(&operations_key(name)) {
                                found.push((i, exp.span));
                            }
                        });
                        collect_type_references(typ, exp.span, index, found);
                        for arg in parameters {
                            collect_constant(&arg.node, arg.span, index, found);
                        }
                    }
                    ast::Primary::ArrayConstructor {
                        typ,
                        low_bound,
                        vals,
                    } => {
                        collect_type_references(typ, exp.span, index, found);
                        work.extend(vals.iter().rev());
                        work.extend(low_bound.as_deref());
                    }
                    ast::Primary::FieldConstructor { typ, fields } => {
                        collect_type_references(typ, exp.span, index, found);
                        work.extend(fields.iter().rev().map(|field| &field.value));
                    }
                    ast::Primary::Force(typ) => {
                        collect_type_references(typ, exp.span, index, found)
                    }
                    _ => {}
                }
            }
            ast::Expression::UnaryExp { exp, .. } => work.push(exp),
            ast::Expression::BinaryExp { left, right, .. } => {
                work.push(right);
                work.push(left);
            }
        }
    }
}

/// Call `f` with each name in a type, including the names in a cluster instance's arguments,
/// without looking inside expressions.
fn type_names(typ: &ast::TypeSpec, f: &mut dyn FnMut(&str)) {
    match typ {
        ast::TypeSpec::Named(name) => f(name),
        ast::TypeSpec::Instance(name, args) => {
            f(name);
            for arg in args {
                constant_names(&arg.node, f);
            }
        }
        ast::TypeSpec::Array(inner) | ast::TypeSpec::Sequence(inner) => type_names(inner, f),
        ast::TypeSpec::Iterator(iter) => {
            for typ in iter
                .args
                .iter()
                .chain(&iter.yields)
                .chain(iter.signals.iter().flat_map(|s| &s.types))
            {
                type_names(typ, f);
            }
        }
        ast::TypeSpec::Procedure(proc) => {
            for typ in proc
                .args
                .iter()
                .chain(&proc.returns)
                .chain(proc.signals.iter().flat_map(|s| &s.types))
            {
                type_names(typ, f);
            }
        }
        ast::TypeSpec::Oneof(fields)
        | ast::TypeSpec::Variant(fields)
        | ast::TypeSpec::Record(fields)
        | ast::TypeSpec::Struct(fields) => {
            for field in fields {
                type_names(&field.typ, f);
            }
        }
        _ => {}
    }
}

/// The names in a constant that can denote a type, as `type_names` finds them. A cluster
/// instance such as `box[u]` is parsed as a bracketed expression.
fn constant_names(value: &ast::Constant, f: &mut dyn FnMut(&str)) {
    match value {
        ast::Constant::Name(name) => f(&name.node),
        ast::Constant::Type(typ) => type_names(typ, f),
        ast::Constant::Bracketed(exp) => {
            if let ast::Expression::Primary(ast::Primary::Instance(name, args)) = &exp.node {
                f(name);
                for arg in args {
                    constant_names(&arg.node, f);
                }
            }
        }
        _ => {}
    }
}

/// Collect the references to equates of the group in a type spec, reporting them at `span`
/// since type specs carry no spans of their own.
fn collect_type_references(
    typ: &ast::TypeSpec,
    span: Option<SourceSpan>,
    index: &Names<'_>,
    found: &mut Vec<(usize, Option<SourceSpan>)>,
) {
    match typ {
        ast::TypeSpec::Instance(name, _) | ast::TypeSpec::Named(name) => {
            if let ast::TypeSpec::Instance(_, args) = typ {
                for arg in args {
                    collect_constant(&arg.node, arg.span, index, found);
                }
            }
            if let Some(i) = index(name) {
                found.push((i, span));
            }
        }
        ast::TypeSpec::Array(inner) | ast::TypeSpec::Sequence(inner) => {
            collect_type_references(inner, span, index, found)
        }
        ast::TypeSpec::Iterator(iter) => {
            for typ in iter
                .args
                .iter()
                .chain(&iter.yields)
                .chain(iter.signals.iter().flat_map(|s| &s.types))
            {
                collect_type_references(typ, span, index, found);
            }
        }
        ast::TypeSpec::Procedure(proc) => {
            for typ in proc
                .args
                .iter()
                .chain(&proc.returns)
                .chain(proc.signals.iter().flat_map(|s| &s.types))
            {
                collect_type_references(typ, span, index, found);
            }
        }
        ast::TypeSpec::Oneof(fields)
        | ast::TypeSpec::Variant(fields)
        | ast::TypeSpec::Record(fields)
        | ast::TypeSpec::Struct(fields) => {
            for field in fields {
                collect_type_references(&field.typ, span, index, found);
            }
        }
        ast::TypeSpec::Rep => {
            if let Some(i) = index(REP) {
                found.push((i, span));
            }
        }
        ast::TypeSpec::Null
        | ast::TypeSpec::Bool
        | ast::TypeSpec::Int
        | ast::TypeSpec::Real
        | ast::TypeSpec::Char
        | ast::TypeSpec::String
        | ast::TypeSpec::Any
        | ast::TypeSpec::Cvt => {}
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Evaluate,
    /// Recover the value of an already checked indirect call target.
    ResolveTarget,
    /// Check the expression's type and constness without performing its operations, for the
    /// right operand of a `cand` or `cor` that short-circuits.
    Check,
}

/// A piece of an indirect call target, as `Evaluator::check_candidates` walks it.
enum TargetPart<'a> {
    Expression(&'a ast::Expression),
    Primary(&'a ast::Primary),
}

/// What evaluating an expression gives: its value, or only its type in check mode.
#[derive(Clone)]
enum Outcome {
    Value(ConstValue),
    Checked(TypeSpec),
}

impl Outcome {
    fn typ(&self) -> TypeSpec {
        match self {
            Outcome::Value(value) => value.typ(),
            Outcome::Checked(typ) => typ.clone(),
        }
    }

    /// This outcome assigned to type `want` (CLU §9.1).
    fn include(self, want: &TypeSpec) -> Result<Self, SemanticError> {
        let typ = self.typ();
        if typ == *want || *want != TypeSpec::Any {
            analyzer::check_expression_type(&typ, want)?;
            return Ok(self);
        }
        Ok(match self {
            Outcome::Value(value) => Outcome::Value(ConstValue::Any(Arc::new(value))),
            Outcome::Checked(_) => Outcome::Checked(TypeSpec::Any),
        })
    }
}

pub(super) struct Evaluator<'a, 'lib> {
    analyzer: &'a Analyzer<'lib>,
    /// The cluster whose routines the names bound as routines refer to, if any.
    cluster: Option<&'a str>,
    parent: Option<&'a Evaluator<'a, 'lib>>,
    binder: Option<&'a Arc<FormalId>>,
    /// The operations declared for the binder, once resolved.
    requirements: Option<Vec<Requirement>>,
    // A use of the set may supply more requirements for the binder in bag[s].
    pending_checks: RefCell<Vec<ast::Spanned<Check>>>,
    /// Requirements of routines such as need[s], checked once the set's declarations resolve.
    routine_checks: RefCell<Vec<ast::Spanned<Check>>>,
    index: HashMap<&'a str, usize>,
    /// The values of the group's equates evaluated so far.
    values: Vec<Option<EquateValue>>,
    /// Each actual evaluated so far, by the address of its syntax. A skipped call's target is
    /// visited more than once, and each visit would otherwise repeat the visits to any skipped
    /// calls in its actuals, doubling the work at every level of nesting.
    actuals: RefCell<HashMap<*const ast::Constant, Actual>>,
}

type Argument = ast::Spanned<ast::Constant>;

/// The built-in operation a routine names. No other routine is constant to call (§8.3.2).
fn called_builtin(routine: &RoutineName) -> Result<&Arc<ResolvedOp>, SemanticError> {
    match routine {
        RoutineName::Builtin(op) => Ok(op),
        RoutineName::Required(id, _) => Err(SemanticError::ParameterOperand(id.name.clone())),
        RoutineName::Instance(i) => Err(SemanticError::NonConstantEquate(i.name.clone())),
        RoutineName::Force(target) => Err(SemanticError::NonConstantEquate(format!(
            "'force[{target}]'"
        ))),
        RoutineName::Named(callee) => {
            Err(SemanticError::NonConstantEquate(match &callee.operation {
                Some(operation) => format!("'{}${operation}'", callee.abstraction),
                None => format!("'{}'", callee.abstraction),
            }))
        }
    }
}

fn argument_span(args: &[Argument]) -> Option<SourceSpan> {
    args.iter()
        .filter_map(|arg| arg.span)
        .reduce(SourceSpan::cover)
}

pub(super) fn index_expression<'a>(
    name: &str,
    args: &'a [Argument],
) -> Result<std::borrow::Cow<'a, ast::SpannedExpression>, SemanticError> {
    if let [arg] = args {
        if let Some(index) = arg.node.index() {
            return Ok(index);
        }
    }
    Err(SemanticError::InvalidActuals(format!(
        "'{name}' requires a single index expression"
    )))
}

impl<'a, 'lib> Evaluator<'a, 'lib> {
    pub(super) fn new(analyzer: &'a Analyzer<'lib>) -> Self {
        Self {
            analyzer,
            cluster: analyzer.cur_cluster_name(),
            parent: None,
            binder: None,
            requirements: None,
            pending_checks: RefCell::default(),
            routine_checks: RefCell::default(),
            index: HashMap::new(),
            values: vec![],
            actuals: RefCell::default(),
        }
    }

    fn evaluate_group(&mut self, equates: &'a [ast::SpannedEquate]) -> Result<(), SemanticError> {
        self.evaluate_set_group(equates, &[], None)
    }

    /// Evaluate a group whose binder, if any, declares `declarations`. They are resolved in
    /// dependency order, before any equate that selects one of the binder's operations.
    fn evaluate_set_group(
        &mut self,
        equates: &'a [ast::SpannedEquate],
        declarations: &[ast::OperationDecl],
        interface: Option<&str>,
    ) -> Result<(), SemanticError> {
        let analyzer = self.analyzer;
        for (i, equate) in equates.iter().enumerate() {
            let name = equate.node.name.as_str();
            // CLU §8.1 allows a type set to reuse names from the surrounding scope.
            let taken = match self.binder {
                Some(id) => name == id.name,
                None => analyzer.in_scope(name),
            };
            if taken || self.index.insert(name, i).is_some() {
                return Err(SemanticError::DuplicateSymbol(name.to_owned()).at(equate.span));
            }
        }
        let scope = self
            .binder
            .map_or(&analyzer.signature_scope, |id| &id.owner);
        let key = |name: &str| format!("{scope}.{name}");
        let operations = self.binder.map(|id| operations_key(&id.name));
        let own = |name: &str| {
            let binder = operations.as_deref() == Some(name);
            self.index
                .get(name)
                .copied()
                .or(binder.then_some(equates.len()))
        };
        let aliases = aliases(self.binder.map(|id| id.name.as_str()), equates, &own);
        let names = |name: &str| aliases.get(name).copied().or_else(|| own(name));
        let declarations = self.binder.map(|_| declarations);
        let (order, needed) = dependency_order(equates, declarations, &names, |name| {
            analyzer.needed_constants.contains(&key(name))
        })?;
        self.values = vec![None; equates.len()];
        if let Some(id) = self.binder {
            self.index.insert(&id.name, self.values.len());
            self.values
                .push(Some(EquateValue::Type(TypeSpec::Parameter(id.clone()))));
        }
        for i in order {
            let Some(equate) = equates.get(i) else {
                self.resolve_declarations(declarations.unwrap_or_default(), interface)?;
                continue;
            };
            let defer = analyzer.defers_constants()
                && !needed[i]
                && match &equate.node.value {
                    ast::Constant::Type(_) | ast::Constant::TypeSet(_) => false,
                    ast::Constant::Name(n) => {
                        self.named_set(&n.node).is_none()
                            && !matches!(
                                self.named_type(&n.node),
                                Ok(_) | Err(SemanticError::MissingParameters(_))
                            )
                    }
                    ast::Constant::Bracketed(e) => !matches!(&e.node,
                        ast::Expression::Primary(ast::Primary::Instance(name, _))
                            if self.local(name).is_none() && analyzer.is_cluster(name)),
                    ast::Constant::Expression(_) => true,
                };
            let first_check = self.pending_checks.get_mut().len();
            let first_routine_check = self.routine_checks.get_mut().len();
            let value = if defer {
                let key = key(&equate.node.name);
                if let Some(target) = self.alias_target(&equate.node.value) {
                    analyzer
                        .deferred_names
                        .borrow_mut()
                        .insert(key.clone(), target);
                }
                EquateValue::Deferred(key)
            } else {
                self.equate(&equate.node.value)
                    .map_err(|e| e.at(equate.span))?
            };
            let checks = &mut self.pending_checks.get_mut()[first_check..];
            let routine_checks = &mut self.routine_checks.get_mut()[first_routine_check..];
            for check in checks.iter_mut().chain(routine_checks) {
                check.span = check.span.or(equate.span);
            }
            self.values[i] = Some(value);
        }
        Ok(())
    }

    fn resolve_declarations(
        &mut self,
        declarations: &[ast::OperationDecl],
        interface: Option<&str>,
    ) -> Result<(), SemanticError> {
        let Some(id) = self.binder else {
            return Err(SemanticError::InvalidState);
        };
        let mut result = vec![];
        self.analyzer
            .resolve_declarations(self, interface, id, declarations, &[], &mut result)?;
        self.requirements = Some(result);
        Ok(())
    }

    fn alias_target(&self, value: &ast::Constant) -> Option<Arc<ast::Spanned<String>>> {
        let ast::Constant::Name(name) = value else {
            return None;
        };
        let key = match self.local(&name.node) {
            Some(Some(EquateValue::Deferred(key))) => key,
            Some(_) => return None,
            None => match self.analyzer.lookup(&name.node) {
                Some(Binding::Deferred(key)) => key,
                Some(_) => return None,
                None => return Some(Arc::new(name.clone())),
            },
        };
        self.analyzer.deferred_names.borrow().get(key).cloned()
    }

    fn local(&self, name: &str) -> Option<&Option<EquateValue>> {
        self.index
            .get(name)
            .map(|&i| &self.values[i])
            .or_else(|| self.parent?.local(name))
    }

    fn named_set(&self, name: &str) -> Option<&Arc<TypeSet>> {
        match self.local(name) {
            Some(Some(EquateValue::TypeSet(set))) => Some(set),
            Some(_) => None,
            None => match self.analyzer.lookup(name) {
                Some(Binding::TypeSet(set)) => Some(set),
                _ => None,
            },
        }
    }

    pub(super) fn type_set(
        &self,
        set: &ast::TypeSet,
        interface: Option<&str>,
    ) -> Result<Arc<TypeSet>, SemanticError> {
        let serial = self.analyzer.next_type_set.get();
        self.analyzer.next_type_set.set(serial + 1);
        let id = Arc::new(FormalId {
            owner: format!("#set{serial}"),
            name: set.binder.node.clone(),
        });
        let mut local = Evaluator::new(self.analyzer);
        local.parent = Some(self);
        local.cluster = self.cluster;
        local.binder = Some(&id);
        local.evaluate_set_group(&set.equates, &set.declarations, interface)?;
        for check in local.routine_checks.take() {
            let bindings = check.node.bindings();
            let operations = self
                .analyzer
                .check_requirements(Some(&local), &check.node.name, &bindings)
                .map_err(|e| e.at(check.span))?;
            self.analyzer.record_operations(&operations);
        }
        Ok(Arc::new(TypeSet {
            binder: super::sem_tree::Parameter::Type(id.clone()),
            requirements: local.requirements.ok_or(SemanticError::InvalidState)?,
            checks: local.pending_checks.into_inner(),
        }))
    }

    fn equate(&self, value: &ast::Constant) -> Result<EquateValue, SemanticError> {
        match value {
            ast::Constant::TypeSet(set) => self.type_set(set, None).map(EquateValue::TypeSet),
            ast::Constant::Type(typ) => self.typespec(typ).map(EquateValue::Type),
            ast::Constant::Bracketed(exp) => {
                if let ast::Expression::Primary(ast::Primary::Instance(name, args)) = &exp.node {
                    if self.local(name).is_none() && self.analyzer.is_cluster(name) {
                        return self.cluster_type(name, args).map(EquateValue::Type);
                    }
                }
                self.evaluate(exp).map(EquateValue::Constant)
            }
            ast::Constant::Expression(exp) => self.evaluate(exp).map(EquateValue::Constant),
            ast::Constant::Name(name) => {
                if let Some(set) = self.named_set(&name.node) {
                    return Ok(EquateValue::TypeSet(set.clone()));
                }
                match self.named_type(&name.node) {
                    Ok(typ) => Ok(EquateValue::Type(typ)),
                    Err(error @ SemanticError::MissingParameters(_)) => Err(error.at(name.span)),
                    Err(_) => self
                        .identifier(&name.node)
                        .map(EquateValue::Constant)
                        .map_err(|e| e.at(name.span)),
                }
            }
        }
    }

    pub(super) fn typespec(&self, typ: &ast::TypeSpec) -> Result<TypeSpec, SemanticError> {
        TypeSpec::resolve(typ, self.rep(), &|name, args| {
            if args.is_empty() {
                self.named_type(name)
            } else {
                self.cluster_type(name, args)
            }
        })
    }

    fn cluster_type(&self, name: &str, args: &[Argument]) -> Result<TypeSpec, SemanticError> {
        if self.local(name).is_some() || !self.analyzer.is_cluster(name) {
            return Err(SemanticError::NotAType(name.into()));
        }
        if self.analyzer.lookup(name).is_none() {
            self.analyzer.record_external(name)?;
        }
        let cluster = Arc::new(ClusterType {
            name: name.to_owned(),
            actuals: self.actuals(name, args)?,
        });
        let span = argument_span(args);
        let bindings: Vec<_> = self
            .analyzer
            .parameters(name)
            .iter()
            .zip(&cluster.actuals)
            .collect();
        match self.binder_scope(&bindings) {
            Some(scope) => scope
                .pending_checks
                .borrow_mut()
                .push(ast::Spanned::new(Check::new(name, &bindings), span)),
            None => {
                self.analyzer
                    .check_requirements(None, name, &bindings)
                    .map_err(|e| e.at(span))?;
            }
        }
        Ok(TypeSpec::Cluster(cluster))
    }

    /// Check the requirements of routine `name` instantiated with `bindings`. If they mention a
    /// type set's binder, the set checks them against its own declarations once they resolve.
    pub(super) fn check_requirements(
        &self,
        name: &str,
        bindings: Bindings<'_>,
        span: Option<SourceSpan>,
    ) -> Result<super::requirements::Operations, SemanticError> {
        match self.binder_scope(bindings) {
            Some(scope) => {
                scope
                    .routine_checks
                    .borrow_mut()
                    .push(ast::Spanned::new(Check::new(name, bindings), span));
                Ok(Default::default())
            }
            None => self.analyzer.check_requirements(None, name, bindings),
        }
    }

    /// The innermost type set whose binder `bindings` mention.
    fn binder_scope(&self, bindings: Bindings<'_>) -> Option<&Self> {
        std::iter::successors(Some(self), |scope| scope.parent).find(|scope| {
            scope.binder.is_some_and(|id| {
                bindings
                    .iter()
                    .any(|(_, a)| a.as_type().is_some_and(|t| t.mentions(id)))
            })
        })
    }

    fn actuals(&self, name: &str, args: &[Argument]) -> Result<Vec<Actual>, SemanticError> {
        let parameters = self.analyzer.parameters(name);
        // A forward-declared cluster can appear in a signature before its formal kinds
        // are known. Analysis revisits the heading after registration.
        let forward = self.analyzer.forward_cluster(name);
        if !forward {
            super::instance::check_parameter_count(name, parameters.len(), args.len())?;
        }
        args.iter()
            .enumerate()
            .map(|(i, arg)| {
                self.actual(&arg.node, parameters.get(i))
                    .map_err(|e| e.at(arg.span))
            })
            .collect()
    }

    fn actual(
        &self,
        arg: &ast::Constant,
        param: Option<&super::sem_tree::Parameter>,
    ) -> Result<Actual, SemanticError> {
        if let Some(actual) = self.actuals.borrow().get(&std::ptr::from_ref(arg)) {
            return Ok(actual.clone());
        }
        let actual = self.evaluate_actual(arg, param)?;
        self.actuals.borrow_mut().insert(arg, actual.clone());
        Ok(actual)
    }

    fn evaluate_actual(
        &self,
        arg: &ast::Constant,
        param: Option<&super::sem_tree::Parameter>,
    ) -> Result<Actual, SemanticError> {
        use super::sem_tree::Parameter;
        let value = self.equate(arg)?;
        if let Some(param) = param {
            match (param, &value) {
                (Parameter::Type(_), EquateValue::Type(_)) => {}
                (Parameter::Constant(_, want), EquateValue::Constant(v)) => {
                    if !self.analyzer.defers_constants() || !matches!(v, ConstValue::Parameter(..))
                    {
                        analyzer::check_expression_type(&v.typ(), want)?;
                    }
                }
                (Parameter::Type(id), _) => {
                    return Err(SemanticError::InvalidActuals(format!(
                        "parameter '{}' requires a type",
                        id.name
                    )))
                }
                (Parameter::Constant(id, typ), EquateValue::TypeSet(_)) => {
                    return Err(SemanticError::InvalidActuals(format!(
                        "parameter '{}' requires a constant of type {typ}, got a type set",
                        id.name
                    )))
                }
                (Parameter::Constant(id, typ), _) => {
                    return Err(SemanticError::InvalidActuals(format!(
                        "parameter '{}' requires a constant of type {typ}, got a type",
                        id.name
                    )))
                }
            }
        }
        Ok(match value {
            EquateValue::Type(t) => Actual::Type(t),
            EquateValue::Constant(c) => match c {
                ConstValue::Parameter(id, _) => Actual::Parameter(id),
                ConstValue::Int(n) => Actual::Int(n),
                ConstValue::Real(r) => Actual::Real(if r == 0.0 { 0 } else { r.to_bits() }),
                ConstValue::Bool(b) => Actual::Bool(b),
                ConstValue::Char(c) => Actual::Char(c),
                ConstValue::String(s) => Actual::String(s),
                ConstValue::Null => Actual::Null,
                _ => return Err(SemanticError::InvalidParameterType(c.typ().to_string())),
            },
            EquateValue::TypeSet(_) => {
                return Err(SemanticError::InvalidActuals(
                    "a type set cannot be used as an argument".into(),
                ))
            }
            EquateValue::Deferred(e) => return Err(SemanticError::SignatureConstant(e)),
        })
    }

    pub(super) fn routine(
        &self,
        name: &str,
        args: &[Argument],
    ) -> Result<ConstValue, SemanticError> {
        if self.named_set(name).is_some() {
            return Err(SemanticError::TypeSetAsValue(name.into()));
        }
        if self.analyzer.is_cluster(name)
            || matches!(self.analyzer.lookup(name), Some(Binding::Type(_)))
        {
            return Err(SemanticError::NotAValue(name.into()));
        }
        let owner = self.analyzer.bound_cluster(self.cluster, name);
        let qualified = owner
            .as_ref()
            .map_or_else(|| name.to_owned(), |c| format!("{}${name}", c.name));
        if owner.is_none() && self.analyzer.parameters(name).is_empty() {
            self.analyzer.routine_constant(name)?;
        }
        let actuals = self.actuals(&qualified, args)?;
        self.analyzer
            .instantiate(self, owner, name, actuals, argument_span(args))
    }

    pub(super) fn operation_arguments(
        &self,
        args: &[Argument],
    ) -> Result<Vec<Actual>, SemanticError> {
        args.iter()
            .map(|arg| self.actual(&arg.node, None).map_err(|e| e.at(arg.span)))
            .collect()
    }

    pub(super) fn operation(
        &self,
        owner: &TypeSpec,
        name: &str,
        params: &[Argument],
    ) -> Result<ConstValue, SemanticError> {
        if let TypeSpec::Parameter(id) = owner {
            let args = self.operation_arguments(params)?;
            let (slot, op) = self.required_operation(id, name, &args)?;
            return Ok(ConstValue::Routine {
                typ: op.typ.clone(),
                routine: RoutineName::Required(id.clone(), slot),
            });
        }
        if let TypeSpec::Cluster(c) = owner {
            self.analyzer.exported_operation(&c.name, name)?;
            let qualified = format!("{}${name}", c.name);
            if !self.analyzer.parameters(&qualified).is_empty() || !c.actuals.is_empty() {
                return self.analyzer.instantiate(
                    self,
                    Some(c.clone()),
                    name,
                    self.actuals(&qualified, params)?,
                    argument_span(params),
                );
            }
        }
        self.analyzer.operation_constant(self, owner, name, params)
    }

    /// Find `id$name[actuals]` among the operations declared by the type set that binds `id`,
    /// or else in the enclosing routine's where clause.
    pub(super) fn required_operation(
        &self,
        id: &FormalId,
        name: &str,
        actuals: &[Actual],
    ) -> Result<(usize, &Requirement), SemanticError> {
        let set = std::iter::successors(Some(self), |scope| scope.parent)
            .find(|scope| scope.binder.is_some_and(|binder| **binder == *id));
        match set {
            // While the set's declarations are being resolved, an operation they select is not
            // yet declared, as in a where clause.
            Some(set) => super::requirements::find_requirement(
                set.requirements.iter().flatten(),
                id,
                name,
                actuals,
            ),
            None => self.analyzer.required_operation(id, name, actuals),
        }
    }

    /// The rep a type in the group sees: the group's own, in a cluster's group, or else the
    /// enclosing cluster's. The group's rep is evaluated before any equate that refers to it.
    fn rep(&self) -> Option<&TypeSpec> {
        match self.local(REP) {
            Some(value) => match value {
                Some(EquateValue::Type(rep)) => Some(rep),
                _ => None,
            },
            None => self.analyzer.cur_rep(),
        }
    }

    /// Resolve a type name, looking in the group before the enclosing scopes.
    fn named_type(&self, name: &str) -> Result<TypeSpec, SemanticError> {
        match self.local(name) {
            Some(value) => match value {
                Some(EquateValue::Type(typ)) => Ok(typ.clone()),
                Some(EquateValue::Deferred(key)) => {
                    Err(self.analyzer.deferred_type_error(name, key))
                }
                Some(EquateValue::Constant(_) | EquateValue::TypeSet(_)) => {
                    Err(SemanticError::NotAType(name.to_owned()))
                }
                None => Err(SemanticError::InvalidState),
            },
            None => self.analyzer.named_type(name),
        }
    }

    fn evaluate(&self, exp: &ast::SpannedExpression) -> Result<ConstValue, SemanticError> {
        // A parenthesized name can alias a formal too. All other references in
        // expressions are operands, even when short-circuiting skips them (§8.3.2).
        if let ast::Expression::Primary(ast::Primary::Identifier(name)) = &exp.node {
            return self.identifier(name).map_err(|e| e.at(exp.span));
        }
        if let ast::Expression::Primary(
            primary @ (ast::Primary::Instance(..)
            | ast::Primary::TypeOperation { .. }
            | ast::Primary::Force(_)),
        ) = &exp.node
        {
            if let Outcome::Value(v) = self
                .primary(primary, Mode::Evaluate)
                .map_err(|e| e.at(exp.span))?
            {
                return Ok(v);
            }
        }
        match self.expression(exp, Mode::Evaluate)? {
            Outcome::Value(value) => Ok(value),
            Outcome::Checked(_) => Err(SemanticError::InvalidState),
        }
    }

    fn expression(
        &self,
        exp: &ast::SpannedExpression,
        mode: Mode,
    ) -> Result<Outcome, SemanticError> {
        let outcome = self
            .expression_node(&exp.node, mode)
            .map_err(|error| error.at(exp.span))?;
        if let Outcome::Value(ConstValue::Routine { routine, .. }) = &outcome {
            let formal = match routine {
                RoutineName::Instance(i) => i.formal(),
                RoutineName::Required(id, _) => Some(id.as_ref()),
                RoutineName::Builtin(op) => op.owner().formal(),
                RoutineName::Force(target) => target.formal(),
                _ => None,
            };
            if let Some(id) = formal {
                return Err(SemanticError::ParameterOperand(id.name.clone()).at(exp.span));
            }
        }
        // Even a literal only gives its type in check mode, so no operation above it runs.
        Ok(match (mode, outcome) {
            (Mode::Check, outcome) => Outcome::Checked(outcome.typ()),
            (Mode::Evaluate | Mode::ResolveTarget, outcome) => outcome,
        })
    }

    fn expression_node(&self, exp: &ast::Expression, mode: Mode) -> Result<Outcome, SemanticError> {
        match exp {
            ast::Expression::Primary(primary) => self.primary(primary, mode),
            ast::Expression::UnaryExp { op, exp } => {
                let operand = self.expression(exp, mode)?;
                eval_unary_operator(*op, operand, exp.span, mode)
            }
            ast::Expression::BinaryExp { op, left, right } => {
                let Some(target) = builtins::binary_operation(*op) else {
                    return self.short_circuit(*op, left, right, mode);
                };
                let left_outcome = self.expression(left, mode)?;
                let right_want =
                    check_constant_binary_left(target, &left_outcome.typ(), left.span)?;
                let right_outcome = self.expression(right, mode)?;
                eval_binary_operator(
                    target,
                    left_outcome,
                    right_outcome,
                    &right_want,
                    right.span,
                    mode,
                )
            }
        }
    }

    /// `cand` and `cor` skip their right operand when the left one decides the result. The
    /// skipped operand is still checked, so it must be a constant `bool` expression.
    fn short_circuit(
        &self,
        op: ast::BinaryOp,
        left: &ast::SpannedExpression,
        right: &ast::SpannedExpression,
        mode: Mode,
    ) -> Result<Outcome, SemanticError> {
        let left_outcome = self.expression(left, mode)?;
        analyzer::check_expression_type(&left_outcome.typ(), &TypeSpec::Bool)
            .map_err(|error| error.at(left.span))?;
        let decided = match &left_outcome {
            Outcome::Value(ConstValue::Bool(b)) => *b == (op == ast::BinaryOp::Cor),
            _ => false,
        };
        // The first pass already checked the skipped branch, including any calls in it.
        if decided && mode == Mode::ResolveTarget {
            return Ok(left_outcome);
        }
        let right_mode = if decided { Mode::Check } else { mode };
        let right_outcome = self.expression(right, right_mode)?;
        analyzer::check_expression_type(&right_outcome.typ(), &TypeSpec::Bool)
            .map_err(|error| error.at(right.span))?;
        match (mode, decided) {
            (Mode::Check, _) => Ok(Outcome::Checked(TypeSpec::Bool)),
            (Mode::Evaluate | Mode::ResolveTarget, true) => Ok(left_outcome),
            (Mode::Evaluate | Mode::ResolveTarget, false) => Ok(right_outcome),
        }
    }

    fn primary(&self, primary: &ast::Primary, mode: Mode) -> Result<Outcome, SemanticError> {
        enum Suffix<'a> {
            Index(&'a ast::SpannedExpression),
            Field(&'a str),
            Call(&'a ast::Primary, &'a [ast::SpannedExpression]),
        }

        let mut root = primary;
        let mut suffixes = Vec::new();
        loop {
            match root {
                ast::Primary::Index { target, index } => {
                    suffixes.push(Suffix::Index(index));
                    root = target;
                }
                ast::Primary::FieldSelection { target, name } => {
                    suffixes.push(Suffix::Field(name));
                    root = target;
                }
                // A call of a name or `T$op` stays a root, so its diagnostics name the routine.
                ast::Primary::Invocation { target, args }
                    if !matches!(
                        **target,
                        ast::Primary::Identifier(_) | ast::Primary::TypeOperation { .. }
                    ) =>
                {
                    suffixes.push(Suffix::Call(target, args));
                    root = target;
                }
                _ => break,
            }
        }
        let mut current = self.primary_root(root, mode)?;
        for suffix in suffixes.into_iter().rev() {
            current = match suffix {
                Suffix::Index(index) => {
                    let op = analyzer::resolve_operation(&current.typ(), "fetch", &[])?;
                    self.evaluate_builtin_call(
                        op,
                        Some((current, None)),
                        std::slice::from_ref(index),
                        mode,
                    )?
                }
                Suffix::Field(name) => {
                    let op = analyzer::resolve_component_get(&current.typ(), name)?;
                    self.evaluate_builtin_call(op, Some((current, None)), &[], mode)?
                }
                Suffix::Call(target, args) => {
                    let target = self.resolve_call_target(target, current)?;
                    self.value_call(target, args, mode)?
                }
            };
        }
        Ok(current)
    }

    fn resolve_call_target(
        &self,
        target: &ast::Primary,
        outcome: Outcome,
    ) -> Result<Outcome, SemanticError> {
        let Outcome::Checked(typ @ TypeSpec::Procedure(_)) = &outcome else {
            return Ok(outcome);
        };
        // Only the selected routine matters, even if its sequence also holds other routines.
        match self.primary(target, Mode::ResolveTarget) {
            Err(error)
                if matches!(
                    error.cause(),
                    SemanticError::ConstantEvaluation(_) | SemanticError::ConstantLimit(_)
                ) =>
            {
                // A signal or limit anywhere in the target hides which routine it selects, so
                // every routine it could select must be constant to call.
                self.check_candidates(&TargetPart::Primary(target), typ, &mut HashMap::new())?;
                Ok(outcome)
            }
            result => result,
        }
    }

    /// Check that each routine of type `typ` that `part` names, or refers to through a constant,
    /// is constant to call. Built-in operations never create routines, so these are all it could
    /// select. `||` is the only operator that gives a routine, so other operators are skipped,
    /// as are constant `any` values, which give one only through `force`. Other positions are
    /// followed even if their type couldn't hold one, which errs toward rejecting.
    ///
    /// `scanned` holds each shared sequence or struct already scanned, so a large constant named
    /// many times is scanned once. It keeps them alive, so a freed address can't be reused by a
    /// value that was never scanned.
    fn check_candidates(
        &self,
        part: &TargetPart,
        typ: &TypeSpec,
        scanned: &mut HashMap<*const ConstValue, Arc<[ConstValue]>>,
    ) -> Result<(), SemanticError> {
        let mut check = |part: TargetPart| self.check_candidates(&part, typ, scanned);
        let mut primary = match part {
            TargetPart::Expression(ast::Expression::Primary(primary)) => primary,
            TargetPart::Expression(ast::Expression::BinaryExp {
                op: ast::BinaryOp::Concat,
                left,
                right,
            }) => {
                check(TargetPart::Expression(&left.node))?;
                return check(TargetPart::Expression(&right.node));
            }
            TargetPart::Expression(_) => return Ok(()),
            TargetPart::Primary(primary) => primary,
        };
        // Peeled in a loop, like `primary`, so a long chain of selections can't overflow the stack.
        while let ast::Primary::Index { target, .. } | ast::Primary::FieldSelection { target, .. } =
            primary
        {
            primary = target;
        }
        let value = match primary {
            // The first pass checked every routine a nested call could call.
            ast::Primary::Invocation { args, .. } => {
                return args
                    .iter()
                    .try_for_each(|arg| check(TargetPart::Expression(&arg.node)));
            }
            ast::Primary::ArrayConstructor { vals, .. } => {
                return vals
                    .iter()
                    .try_for_each(|val| check(TargetPart::Expression(&val.node)))
            }
            ast::Primary::FieldConstructor { fields, .. } => {
                return fields
                    .iter()
                    .try_for_each(|field| check(TargetPart::Expression(&field.value.node)))
            }
            ast::Primary::Instance(name, args) => {
                if self.local(name).is_some() || self.analyzer.is_value(name) {
                    self.identifier(name)?
                } else {
                    self.routine(name, args)?
                }
            }
            _ => match self.primary_root(primary, Mode::Check)? {
                Outcome::Value(value) => value,
                Outcome::Checked(_) => return Ok(()),
            },
        };
        let mut pending = vec![&value];
        while let Some(value) = pending.pop() {
            match value {
                ConstValue::Routine {
                    typ: found,
                    routine,
                } if found == typ => check_constant_signature(called_builtin(routine)?)?,
                ConstValue::Sequence { elems: values, .. }
                | ConstValue::Struct { fields: values, .. } => {
                    if scanned.insert(values.as_ptr(), values.clone()).is_none() {
                        pending.extend(values.iter());
                    }
                }
                ConstValue::Oneof { payload, .. } => pending.push(payload),
                _ => {}
            }
        }
        Ok(())
    }

    fn primary_root(&self, primary: &ast::Primary, mode: Mode) -> Result<Outcome, SemanticError> {
        let value = match primary {
            ast::Primary::Instance(name, args) => {
                if self.local(name).is_some() || self.analyzer.is_value(name) {
                    let index = index_expression(name, args)?;
                    let target =
                        self.primary_root(&ast::Primary::Identifier(name.clone()), mode)?;
                    let op = analyzer::resolve_operation(&target.typ(), "fetch", &[])?;
                    return self.evaluate_builtin_call(
                        op,
                        Some((target, None)),
                        std::slice::from_ref(&index),
                        mode,
                    );
                }
                self.routine(name, args)?
            }
            ast::Primary::Nil => ConstValue::Null,
            ast::Primary::BoolLiteral(b) => ConstValue::Bool(*b),
            ast::Primary::IntLiteral(i) => ConstValue::Int(*i),
            ast::Primary::RealLiteral(r) => ConstValue::Real(analyzer::check_real_literal(*r)?),
            ast::Primary::CharLiteral(c) => ConstValue::Char(*c),
            ast::Primary::StringLiteral(s) => ConstValue::String(s.clone()),
            ast::Primary::Identifier(name) => match self.identifier(name)? {
                ConstValue::Parameter(id, _) => {
                    return Err(SemanticError::ParameterOperand(id.name.clone()))
                }
                value => value,
            },
            ast::Primary::Invocation { target, args } => match &**target {
                ast::Primary::TypeOperation {
                    typ,
                    name,
                    parameters,
                } => return self.builtin_call(typ, name, parameters, args, mode),
                ast::Primary::Identifier(name) => return self.equate_call(name, args, mode),
                _ => unreachable!("calls through other targets are peeled before primary_root"),
            },
            ast::Primary::Index { .. } | ast::Primary::FieldSelection { .. } => {
                unreachable!("suffixes are peeled before primary_root")
            }
            ast::Primary::ArrayConstructor {
                typ,
                low_bound,
                vals,
            } => return self.sequence_constructor(typ, low_bound.as_deref(), vals, mode),
            ast::Primary::FieldConstructor { typ, fields } => {
                return self.field_constructor(typ, fields, mode)
            }
            ast::Primary::TypeOperation {
                typ,
                name,
                parameters,
            } => {
                let owner = self.typespec(typ)?;
                self.operation(&owner, name, parameters)?
            }
            ast::Primary::Up(_) => return Err(SemanticError::NonConstantEquate("'up'".to_owned())),
            ast::Primary::Down(_) => {
                return Err(SemanticError::NonConstantEquate("'down'".to_owned()))
            }
            ast::Primary::Force(typ) => ConstValue::force(self.typespec(typ)?),
        };
        Ok(Outcome::Value(value))
    }

    /// A sequence constructor is a constant when its elements are (CLU §10.6.2); an array
    /// constructor never is, since arrays are mutable.
    fn sequence_constructor(
        &self,
        typ: &ast::TypeSpec,
        low_bound: Option<&ast::SpannedExpression>,
        vals: &[ast::SpannedExpression],
        mode: Mode,
    ) -> Result<Outcome, SemanticError> {
        let elem_type = match self.typespec(typ)? {
            TypeSpec::Sequence(elem_type) => elem_type,
            TypeSpec::Array(_) => {
                return Err(SemanticError::NonConstantEquate(
                    "array constructor".to_owned(),
                ))
            }
            other => {
                return Err(SemanticError::TypeMismatch(
                    other.to_string(),
                    "Array or Sequence".to_string(),
                ))
            }
        };
        if let Some(low) = low_bound {
            return Err(SemanticError::SequenceLowBound.at(low.span));
        }
        let mut elems = Vec::with_capacity(vals.len());
        let mut total = 0;
        for val in vals {
            let outcome = self
                .expression(val, mode)?
                .include(&elem_type)
                .map_err(|error| error.at(val.span))?;
            if let Outcome::Value(value) = outcome {
                // Checked per element, so repeating a large equate can't pile up copies first.
                total += expansion_size(&value, 1)? + 1;
                if total > MAX_CONSTANT_EXPANSION_SIZE {
                    return Err(expansion_too_large());
                }
                elems.push(value);
            }
        }
        match mode {
            Mode::Check => Ok(Outcome::Checked(TypeSpec::Sequence(elem_type))),
            Mode::Evaluate | Mode::ResolveTarget => {
                new_sequence(&elem_type, elems).map(Outcome::Value)
            }
        }
    }

    /// A struct constructor is a constant when its components are (CLU §8.3.2, §10.6.4); a
    /// record constructor never is, since records are mutable. §10.6.4 evaluates a grouped
    /// expression once per name, but a constant expression has no side effects, so evaluating it
    /// once per group and sharing the value gives the same struct.
    fn field_constructor(
        &self,
        typ: &ast::TypeSpec,
        groups: &[ast::FieldInit],
        mode: Mode,
    ) -> Result<Outcome, SemanticError> {
        let typ = self.typespec(typ)?;
        if let TypeSpec::Record(_) = typ {
            return Err(SemanticError::NonConstantEquate(
                "record constructor".to_owned(),
            ));
        }
        let (spec_fields, group_indices) = analyzer::field_groups(&typ, groups)?;
        let mut fields = vec![None; spec_fields.as_slice().len()];
        let mut total = 0;
        for (group, indices) in groups.iter().zip(group_indices) {
            let outcome = self.expression(&group.value, mode)?;
            for index in indices {
                let field = outcome
                    .clone()
                    .include(&spec_fields.as_slice()[index].typ)
                    .map_err(|error| error.at(group.value.span))?;
                if let Outcome::Value(value) = field {
                    // Checked per field, so repeating a large equate can't pile up copies first.
                    total += expansion_size(&value, 1)? + 1;
                    if total > MAX_CONSTANT_EXPANSION_SIZE {
                        return Err(expansion_too_large());
                    }
                    fields[index] = Some(value);
                }
            }
        }
        match mode {
            Mode::Check => Ok(Outcome::Checked(typ)),
            Mode::Evaluate | Mode::ResolveTarget => {
                let fields = fields
                    .into_iter()
                    .collect::<Option<Arc<[ConstValue]>>>()
                    .ok_or(SemanticError::InvalidState)?;
                check_expansion(ConstValue::Struct { typ, fields }).map(Outcome::Value)
            }
        }
    }

    fn identifier(&self, name: &str) -> Result<ConstValue, SemanticError> {
        if let Some(value) = self.local(name) {
            return match value {
                Some(EquateValue::Constant(value)) => Ok(value.clone()),
                Some(EquateValue::Type(_)) => Err(SemanticError::NotAValue(name.to_owned())),
                Some(EquateValue::TypeSet(_)) => {
                    Err(SemanticError::TypeSetAsValue(name.to_owned()))
                }
                Some(EquateValue::Deferred(e)) => Err(SemanticError::SignatureConstant(e.clone())),
                None => Err(SemanticError::InvalidState),
            };
        }
        match self.analyzer.lookup(name) {
            Some(Binding::Constant { value, .. }) => Ok(value.clone()),
            Some(Binding::Type(_)) => Err(SemanticError::NotAValue(name.to_owned())),
            Some(Binding::TypeSet(_)) => Err(SemanticError::TypeSetAsValue(name.to_owned())),
            Some(Binding::Variable(_)) => {
                Err(SemanticError::NonConstantEquate(format!("'{name}'")))
            }
            Some(Binding::Procedure) => self.analyzer.bound_routine_constant(self.cluster, name),
            Some(Binding::Deferred(e)) => Err(SemanticError::SignatureConstant(e.clone())),
            None => {
                let value = self.analyzer.routine_constant(name)?;
                self.analyzer.record_external(name)?;
                Ok(value)
            }
        }
    }

    /// A call through an equate that names a built-in operation is that operation's call, as if
    /// it were written `T$op(...)`, and one that names a required operation reports the parameter
    /// as `t$op(...)` does. Calling any other name never gives a constant.
    fn equate_call(
        &self,
        name: &str,
        args: &[ast::SpannedExpression],
        mode: Mode,
    ) -> Result<Outcome, SemanticError> {
        let value = match self.local(name) {
            Some(value) => match value {
                Some(EquateValue::Constant(value)) => Some(value),
                Some(EquateValue::Deferred(key)) => {
                    return Err(SemanticError::SignatureConstant(key.clone()))
                }
                Some(EquateValue::Type(_) | EquateValue::TypeSet(_)) => None,
                None => return Err(SemanticError::InvalidState),
            },
            None => match self.analyzer.lookup(name) {
                Some(Binding::Deferred(key)) => {
                    return Err(SemanticError::SignatureConstant(key.clone()))
                }
                Some(Binding::Constant { value, .. }) => Some(value),
                _ => None,
            },
        };
        let op = match value {
            Some(ConstValue::Routine {
                typ: TypeSpec::Iterator(_),
                ..
            }) => return Err(SemanticError::IteratorCall(name.to_owned())),
            Some(ConstValue::Routine {
                routine: RoutineName::Builtin(op),
                ..
            }) => op.as_ref().clone(),
            Some(ConstValue::Routine {
                routine: RoutineName::Required(id, _),
                ..
            }) => return Err(SemanticError::ParameterOperand(id.name.clone())),
            _ => return Err(SemanticError::NonConstantEquate(format!("'{name}'"))),
        };
        self.evaluate_builtin_call(op, None, args, mode)
    }

    /// A call through any other expression is a call of the routine its target gives, which is
    /// constant only for a built-in operation.
    fn value_call(
        &self,
        target: Outcome,
        args: &[ast::SpannedExpression],
        mode: Mode,
    ) -> Result<Outcome, SemanticError> {
        match target {
            Outcome::Value(ConstValue::Routine {
                typ: typ @ TypeSpec::Iterator(_),
                ..
            }) => Err(SemanticError::NotProcedureType(typ.to_string())),
            Outcome::Value(ConstValue::Routine { routine, .. }) => {
                let op = called_builtin(&routine)?;
                self.evaluate_builtin_call(op.as_ref().clone(), None, args, mode)
            }
            Outcome::Checked(TypeSpec::Procedure(signature)) => {
                self.check_value_call(&signature, args)
            }
            other => Err(SemanticError::NotProcedureType(other.typ().to_string())),
        }
    }

    /// Check a skipped call whose target could not be computed.
    fn check_value_call(
        &self,
        signature: &RoutineType,
        args: &[ast::SpannedExpression],
    ) -> Result<Outcome, SemanticError> {
        analyzer::check_argument_count("expression", args.len(), signature.args.len())?;
        if !signature
            .args
            .iter()
            .chain(&signature.results)
            .all(is_constant_type)
        {
            return Err(SemanticError::NonConstantEquate(format!(
                "a call of type '{}'",
                TypeSpec::Procedure(Arc::new(signature.clone()))
            )));
        }
        let result = analyzer::single_result("expression", &signature.results)?.clone();
        for (arg, want) in args.iter().zip(&signature.args) {
            self.expression(arg, Mode::Check)?
                .include(want)
                .map_err(|error| error.at(arg.span))?;
        }
        Ok(Outcome::Checked(result))
    }

    fn builtin_call(
        &self,
        typ: &ast::TypeSpec,
        name: &str,
        parameters: &[Argument],
        args: &[ast::SpannedExpression],
        mode: Mode,
    ) -> Result<Outcome, SemanticError> {
        let owner = self.typespec(typ)?;
        if let TypeSpec::Parameter(id) = &owner {
            self.operation(&owner, name, parameters)?;
            return Err(SemanticError::ParameterOperand(id.name.clone()));
        }
        if let TypeSpec::Cluster(cluster) = &owner {
            return Err(SemanticError::NonConstantEquate(format!(
                "'{cluster}${name}'"
            )));
        }
        let op = analyzer::resolve_operation(&owner, name, parameters)?;
        self.evaluate_builtin_call(op, None, args, mode)
    }

    fn evaluate_builtin_call(
        &self,
        op: ResolvedOp,
        first: Option<(Outcome, Option<SourceSpan>)>,
        args: &[ast::SpannedExpression],
        mode: Mode,
    ) -> Result<Outcome, SemanticError> {
        let arg_count = args.len() + usize::from(first.is_some());
        analyzer::check_argument_count(&op, arg_count, op.args().len())?;
        check_constant_signature(&op)?;
        let result_type = analyzer::single_result(&op, op.returns())?;

        let outcomes = first
            .into_iter()
            .map(|(outcome, span)| (Ok(outcome), span))
            .chain(
                args.iter()
                    .map(|arg| (self.expression(arg, mode), arg.span)),
            );
        let mut values = Vec::with_capacity(arg_count);
        for ((outcome, span), want) in outcomes.zip(op.args()) {
            let outcome = outcome?.include(want).map_err(|error| error.at(span))?;
            if let Outcome::Value(value) = outcome {
                values.push(value);
            }
        }
        if mode == Mode::Check {
            return Ok(Outcome::Checked(result_type.clone()));
        }
        Ok(Outcome::Value(apply_builtin(&op, &values)?))
    }
}

fn check_constant_signature(op: &ResolvedOp) -> Result<(), SemanticError> {
    let constant = op.operations.as_ref().is_none_or(|ops| {
        ops.records
            .iter()
            .all(|r| matches!(r.source, super::requirements::Source::Builtin(_)))
    }) && is_constant_type(op.owner())
        && op.args().iter().all(is_constant_type)
        && op.returns().iter().all(is_constant_type);
    if !constant {
        return Err(SemanticError::NonConstantEquate(format!("'{op}'")));
    }
    Ok(())
}

// Operator helpers stay non-recursive so `ResolvedOp` doesn't grow `expression_node`'s stack frame.
fn eval_unary_operator(
    op: ast::UnaryOp,
    operand: Outcome,
    span: Option<SourceSpan>,
    mode: Mode,
) -> Result<Outcome, SemanticError> {
    let resolved = analyzer::resolve_operation(&operand.typ(), builtins::unary_operation(op), &[])?;
    analyzer::check_argument_count(&resolved, 1, resolved.args().len())?;
    check_constant_signature(&resolved)?;
    let result_type = analyzer::single_result(&resolved, resolved.returns())?;
    analyzer::check_expression_type(&operand.typ(), &resolved.args()[0])
        .map_err(|error| error.at(span))?;
    match (mode, operand) {
        (Mode::Evaluate | Mode::ResolveTarget, Outcome::Value(value)) => {
            Ok(Outcome::Value(apply_builtin(&resolved, &[value])?))
        }
        _ => Ok(Outcome::Checked(result_type.clone())),
    }
}

fn check_constant_binary_left(
    target: builtins::BinaryOpTarget,
    left_typ: &TypeSpec,
    span: Option<SourceSpan>,
) -> Result<TypeSpec, SemanticError> {
    let resolved = analyzer::resolve_operation(left_typ, target.name, &[])?;
    analyzer::check_argument_count(&resolved, 2, resolved.args().len())?;
    check_constant_signature(&resolved)?;
    analyzer::single_result(&resolved, resolved.returns())?;
    analyzer::check_expression_type(left_typ, &resolved.args()[0])
        .map_err(|error| error.at(span))?;
    Ok(resolved.args()[1].clone())
}

fn eval_binary_operator(
    target: builtins::BinaryOpTarget,
    left: Outcome,
    right: Outcome,
    right_want: &TypeSpec,
    right_span: Option<SourceSpan>,
    mode: Mode,
) -> Result<Outcome, SemanticError> {
    analyzer::check_expression_type(&right.typ(), right_want)
        .map_err(|error| error.at(right_span))?;
    let resolved = analyzer::resolve_operation(&left.typ(), target.name, &[])?;
    let result_type = analyzer::single_result(&resolved, resolved.returns())?;
    let result = match (mode, left, right) {
        (Mode::Evaluate | Mode::ResolveTarget, Outcome::Value(a), Outcome::Value(b)) => {
            Outcome::Value(apply_builtin(&resolved, &[a, b])?)
        }
        _ => Outcome::Checked(result_type.clone()),
    };
    if target.negated {
        eval_unary_operator(ast::UnaryOp::Not, result, None, mode)
    } else {
        Ok(result)
    }
}

fn apply_builtin(op: &ResolvedOp, values: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    match op.op().implementation {
        Implementation::Inline(InlineOp::Null(null_op)) => apply_null(null_op, values),
        Implementation::Inline(InlineOp::Bool(bool_op)) => apply_bool(bool_op, values),
        Implementation::Inline(InlineOp::Int(int_op)) => {
            let ints = values
                .iter()
                .map(|value| match value {
                    ConstValue::Int(i) => Ok(*i),
                    _ => Err(SemanticError::InvalidState),
                })
                .collect::<Result<Vec<_>, _>>()?;
            apply_int(int_op, &ints)
        }
        Implementation::Inline(InlineOp::Real(real_op)) => apply_real(real_op, values),
        Implementation::Inline(InlineOp::Char(char_op)) => apply_char(char_op, values),
        Implementation::Inline(InlineOp::Union(_)) | Implementation::Helper(_)
            if matches!(op.owner(), TypeSpec::Oneof(_)) =>
        {
            apply_oneof(op, values)
        }
        Implementation::Inline(InlineOp::Component(_)) | Implementation::Helper(_)
            if matches!(op.owner(), TypeSpec::Struct(_)) =>
        {
            apply_struct(op, values)
        }
        // A routine constant names one routine, so identity is equality.
        Implementation::Inline(InlineOp::Identity)
            if matches!(op.owner(), TypeSpec::Procedure(_) | TypeSpec::Iterator(_)) =>
        {
            match values {
                [a, b] => Ok(ConstValue::Bool(a == b)),
                _ => Err(SemanticError::InvalidState),
            }
        }
        Implementation::Inline(InlineOp::ReturnArgument) => match values {
            [value] => Ok(value.clone()),
            _ => Err(SemanticError::InvalidState),
        },
        Implementation::Inline(
            InlineOp::Component(_) | InlineOp::Union(_) | InlineOp::Identity,
        )
        | Implementation::Iterator(_)
        | Implementation::Helper(_) => Err(SemanticError::InvalidState),
        Implementation::Collection { .. } => apply_sequence(op, values),
        Implementation::Runtime(_) => apply_runtime(op, values),
    }
}

fn apply_oneof(op: &ResolvedOp, values: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    use ConstValue::{Bool, Oneof};
    use Implementation::{Helper, Inline};
    use InlineOp::Union;

    match (op.op().implementation, values) {
        (Inline(Union(UnionOp::Make)), [payload]) => check_expansion(Oneof {
            constructor: Arc::new(op.clone()),
            payload: Arc::new(payload.clone()),
        }),
        (Inline(Union(UnionOp::Is)), [Oneof { constructor, .. }]) => {
            Ok(Bool(constructor.selector() == op.selector()))
        }
        (
            Inline(Union(UnionOp::Value)),
            [Oneof {
                constructor,
                payload,
            }],
        ) => {
            if constructor.selector() != op.selector() {
                return Err(signal(&op.to_string(), "wrong_tag"));
            }
            Ok(payload.as_ref().clone())
        }
        // For constant payloads that support both comparisons, equal and similar agree.
        (Helper(HelperOp::Compare(_)), [a, b]) => Ok(Bool(a == b)),
        (Helper(HelperOp::Copy), [value]) => Ok(value.clone()),
        _ => Err(SemanticError::InvalidState),
    }
}

fn apply_struct(op: &ResolvedOp, values: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    use ComponentOp::Get;
    use ConstValue::{Bool, Struct};
    use Implementation::{Helper, Inline};

    match (op.op().implementation, op.selector(), values) {
        (Inline(InlineOp::Component(Get)), Some(index), [Struct { fields, .. }]) => fields
            .get(index)
            .cloned()
            .ok_or(SemanticError::InvalidState),
        (Helper(HelperOp::Replace), Some(index), [Struct { typ, fields }, value]) => {
            let mut replaced = fields.to_vec();
            *replaced.get_mut(index).ok_or(SemanticError::InvalidState)? = value.clone();
            check_expansion(Struct {
                typ: typ.clone(),
                fields: replaced.into(),
            })
        }
        // As for oneofs, equal and similar agree for constant components that support both.
        (Helper(HelperOp::Compare(_)), None, [a, b]) => Ok(Bool(a == b)),
        (Helper(HelperOp::Copy), None, [value]) => Ok(value.clone()),
        _ => Err(SemanticError::Unsupported(format!(
            "constant evaluation of '{op}'"
        ))),
    }
}

fn apply_null(op: NullOp, args: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    use ConstValue::{Bool, Null};
    match (op, args) {
        (NullOp::Equal, &[Null, Null]) => Ok(Bool(true)),
        (NullOp::Copy, &[Null]) => Ok(Null),
        _ => Err(SemanticError::InvalidState),
    }
}

fn apply_bool(op: BoolOp, args: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    use ConstValue::Bool;
    match (op, args) {
        (BoolOp::And, &[Bool(a), Bool(b)]) => Ok(Bool(a && b)),
        (BoolOp::Or, &[Bool(a), Bool(b)]) => Ok(Bool(a || b)),
        (BoolOp::Not, &[Bool(a)]) => Ok(Bool(!a)),
        (BoolOp::Equal, &[Bool(a), Bool(b)]) => Ok(Bool(a == b)),
        (BoolOp::Copy, &[Bool(a)]) => Ok(Bool(a)),
        _ => Err(SemanticError::InvalidState),
    }
}

fn apply_char(op: CharOp, args: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    use ConstValue::{Bool, Char, Int};
    match (op, args) {
        (CharOp::I2c, &[Int(i)]) => u8::try_from(i)
            .map(|byte| Char(CluChar(byte)))
            .map_err(|_| signal("char$i2c", "illegal_char")),
        (CharOp::C2i, &[Char(c)]) => Ok(Int(i64::from(c.0))),
        (CharOp::Lt, &[Char(a), Char(b)]) => Ok(Bool(a.0 < b.0)),
        (CharOp::Le, &[Char(a), Char(b)]) => Ok(Bool(a.0 <= b.0)),
        (CharOp::Ge, &[Char(a), Char(b)]) => Ok(Bool(a.0 >= b.0)),
        (CharOp::Gt, &[Char(a), Char(b)]) => Ok(Bool(a.0 > b.0)),
        (CharOp::Equal, &[Char(a), Char(b)]) => Ok(Bool(a.0 == b.0)),
        (CharOp::Copy, &[Char(c)]) => Ok(Char(c)),
        _ => Err(SemanticError::InvalidState),
    }
}

/// Apply an operation that libcluck implements, computing what the runtime function would.
fn apply_runtime(op: &ResolvedOp, values: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    use ConstValue::{Bool, Char, Int, Real, Sequence, String};
    match (op.op().owner, op.op().name, values) {
        (BuiltinType::String, "size", [String(s)]) => byte_count(s.0.len()).map(Int),
        (BuiltinType::String, "empty", [String(s)]) => Ok(Bool(s.0.is_empty())),
        (BuiltinType::String, "fetch", [String(s), Int(i)]) => string_fetch(&s.0, *i).map(Char),
        (BuiltinType::String, "indexc", [Char(c), String(s)]) => {
            string_index(&[c.0], &s.0).map(Int)
        }
        (BuiltinType::String, "indexs", [String(pattern), String(s)]) => {
            string_index(&pattern.0, &s.0).map(Int)
        }
        // Slices of bytes compare as unsigned values, element by element, as libcluck does.
        (BuiltinType::String, "lt", [String(a), String(b)]) => Ok(Bool(a.0 < b.0)),
        (BuiltinType::String, "le", [String(a), String(b)]) => Ok(Bool(a.0 <= b.0)),
        (BuiltinType::String, "ge", [String(a), String(b)]) => Ok(Bool(a.0 >= b.0)),
        (BuiltinType::String, "gt", [String(a), String(b)]) => Ok(Bool(a.0 > b.0)),
        (BuiltinType::String, "equal" | "similar", [String(a), String(b)]) => Ok(Bool(a.0 == b.0)),
        (BuiltinType::String, "copy", [String(s)]) => Ok(String(s.clone())),
        (BuiltinType::String, "c2s", [Char(c)]) => Ok(String(CluString::from(&[c.0][..]))),
        (BuiltinType::String, "concat", [String(a), String(b)]) => {
            string_concat(&a.0, &b.0, "string$concat").map(String)
        }
        (BuiltinType::String, "append", [String(s), Char(c)]) => {
            string_concat(&s.0, &[c.0], "string$append").map(String)
        }
        (BuiltinType::String, "rest", [String(s), Int(i)]) => {
            string_rest(&s.0, *i).map(CluString::from).map(String)
        }
        (BuiltinType::String, "substr", [String(s), Int(i), Int(len)]) => {
            string_substr(&s.0, *i, *len)
                .map(CluString::from)
                .map(String)
        }
        (BuiltinType::String, "s2sc", [String(s)]) => {
            if s.0.len() > MAX_CONSTANT_EXPANSION_SIZE {
                return Err(expansion_too_large());
            }
            let chars = s.0.iter().map(|&byte| Char(CluChar(byte))).collect();
            new_sequence(&TypeSpec::Char, chars)
        }
        (BuiltinType::String, "sc2s", [Sequence { elems, .. }]) => elems
            .iter()
            .map(|elem| match elem {
                Char(c) => Ok(c.0),
                _ => Err(SemanticError::InvalidState),
            })
            .collect::<Result<Vec<u8>, _>>()
            .map(|bytes| String(CluString::from(bytes))),
        (BuiltinType::Int, "parse", [String(s)]) => int_parse(&s.0).map(Int),
        (BuiltinType::Int, "unparse", [Int(i)]) => {
            Ok(String(CluString::from(i.to_string().into_bytes())))
        }
        (BuiltinType::Real, "parse", [String(s)]) => real_parse(&s.0).map(Real),
        (BuiltinType::Real, "unparse", [Real(r)]) => {
            real_unparse(*r).map(|literal| String(CluString::from(literal.into_bytes())))
        }
        (BuiltinType::Real, "exponent", [Real(r)]) if *r == 0.0 => {
            Err(signal("real$exponent", "undefined"))
        }
        (BuiltinType::Real, "exponent", [Real(r)]) => Ok(Int(standard_form(*r)?.1)),
        (BuiltinType::Real, "mantissa", [Real(r)]) if *r == 0.0 => Ok(Real(0.0)),
        (BuiltinType::Real, "mantissa", [Real(r)]) => Ok(Real(standard_form(*r)?.0)),
        (BuiltinType::Sequence, _, _) => apply_sequence(op, values),
        _ => Err(SemanticError::Unsupported(format!(
            "constant evaluation of '{op}'"
        ))),
    }
}

/// Each use rebuilds the constant with one call per sequence element and oneof constructor, and
/// one store per struct field.
const MAX_CONSTANT_EXPANSION_SIZE: usize = 65_536;
/// Bound recursion when evaluating and lowering values built across multiple equates.
const MAX_CONSTANT_NESTING: usize = 64;

/// Apply a sequence operation, as libcluck's sequence.cpp does.
fn apply_sequence(op: &ResolvedOp, values: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    use ConstValue::{Bool, Int, Sequence};
    let TypeSpec::Sequence(elem_type) = op.owner() else {
        return Err(SemanticError::InvalidState);
    };
    let make = |elems: Vec<ConstValue>| new_sequence(elem_type, elems);
    match (op.op().name, values) {
        ("new", []) => make(vec![]),
        ("equal" | "similar", [a, b]) => Ok(Bool(a == b)),
        ("copy", [value]) => Ok(value.clone()),
        ("fill" | "fill_copy", [Int(size), elem]) => {
            if *size < 0 {
                return Err(signal(&op.to_string(), "negative_size"));
            }
            if *size == 0 {
                return make(vec![]);
            }
            let total = u64::try_from(expansion_size(elem, 1)? + 1)
                .ok()
                .and_then(|each| each.checked_mul(*size as u64));
            match total {
                Some(total) if total <= MAX_CONSTANT_EXPANSION_SIZE as u64 => {
                    make(vec![elem.clone(); *size as usize])
                }
                _ => Err(expansion_too_large()),
            }
        }
        ("e2s", [elem]) => make(vec![elem.clone()]),
        ("size", [Sequence { elems, .. }]) => byte_count(elems.len()).map(Int),
        ("empty", [Sequence { elems, .. }]) => Ok(Bool(elems.is_empty())),
        ("fetch", [Sequence { elems, .. }, Int(index)]) => {
            let position = sequence_position(elems, *index, "sequence$fetch")?;
            Ok(elems[position].clone())
        }
        ("bottom", [Sequence { elems, .. }]) => elems
            .first()
            .cloned()
            .ok_or_else(|| signal("sequence$bottom", "bounds")),
        ("top", [Sequence { elems, .. }]) => elems
            .last()
            .cloned()
            .ok_or_else(|| signal("sequence$top", "bounds")),
        ("replace", [Sequence { elems, .. }, Int(index), elem]) => {
            let position = sequence_position(elems, *index, "sequence$replace")?;
            let mut replaced = elems.to_vec();
            replaced[position] = elem.clone();
            make(replaced)
        }
        ("addh", [Sequence { elems, .. }, elem]) => {
            make(elems.iter().chain([elem]).cloned().collect())
        }
        ("addl", [Sequence { elems, .. }, elem]) => {
            make([elem].into_iter().chain(elems.iter()).cloned().collect())
        }
        ("remh", [Sequence { elems, .. }]) => match elems.split_last() {
            Some((_, rest)) => make(rest.to_vec()),
            None => Err(signal("sequence$remh", "bounds")),
        },
        ("reml", [Sequence { elems, .. }]) => match elems.split_first() {
            Some((_, rest)) => make(rest.to_vec()),
            None => Err(signal("sequence$reml", "bounds")),
        },
        ("concat", [Sequence { elems: first, .. }, Sequence { elems: second, .. }]) => {
            make([&first[..], &second[..]].concat())
        }
        // The start is checked before the count, and the count is clamped to what's left.
        ("subseq", [Sequence { elems, .. }, Int(index), Int(count)]) => {
            let start = usize::try_from(*index)
                .ok()
                .and_then(|index| index.checked_sub(1))
                .filter(|&start| start <= elems.len())
                .ok_or_else(|| signal("sequence$subseq", "bounds"))?;
            if *count < 0 {
                return Err(signal("sequence$subseq", "negative_size"));
            }
            let available = elems.len() - start;
            let len = (*count as u64).min(available as u64) as usize;
            make(elems[start..start + len].to_vec())
        }
        _ => Err(SemanticError::Unsupported(format!(
            "constant evaluation of '{op}'"
        ))),
    }
}

fn new_sequence(elem_type: &TypeSpec, elems: Vec<ConstValue>) -> Result<ConstValue, SemanticError> {
    check_expansion(ConstValue::Sequence {
        elem_type: elem_type.clone(),
        elems: elems.into(),
    })
}

fn check_expansion(value: ConstValue) -> Result<ConstValue, SemanticError> {
    expansion_size(&value, 0)?;
    Ok(value)
}

fn expansion_size(value: &ConstValue, depth: usize) -> Result<usize, SemanticError> {
    // A oneof expands to one constructor call, a sequence to one addh call per element and a
    // struct to one store per field.
    let children = match value {
        ConstValue::Oneof { payload, .. } => std::slice::from_ref(payload.as_ref()),
        ConstValue::Sequence { elems, .. } => elems.as_ref(),
        ConstValue::Struct { fields, .. } => fields.as_ref(),
        ConstValue::Any(value) => return expansion_size(value, depth),
        _ => return Ok(0),
    };
    if depth == MAX_CONSTANT_NESTING {
        return Err(SemanticError::ConstantLimit(format!(
            "constant nesting exceeds {MAX_CONSTANT_NESTING} levels of sequence, struct and oneof values"
        )));
    }
    let mut size = 0;
    for child in children {
        size += expansion_size(child, depth + 1)? + 1;
        if size > MAX_CONSTANT_EXPANSION_SIZE {
            return Err(expansion_too_large());
        }
    }
    Ok(size)
}

fn expansion_too_large() -> SemanticError {
    SemanticError::ConstantLimit(format!(
        "expansion exceeds {MAX_CONSTANT_EXPANSION_SIZE} sequence elements, struct fields and oneof constructors combined"
    ))
}

/// Where the element at a 1-based index is, or a `bounds` signal from `op`.
fn sequence_position(elems: &[ConstValue], index: i64, op: &str) -> Result<usize, SemanticError> {
    usize::try_from(index)
        .ok()
        .and_then(|index| index.checked_sub(1))
        .filter(|&position| position < elems.len())
        .ok_or_else(|| signal(op, "bounds"))
}

/// Split a nonzero real into the mantissa and exponent of its standard form, as libcluck does:
/// the exponent is that of the real's exact decimal expansion, and the mantissa is those exact
/// digits rounded once. Dividing by a power of ten would round twice and give `0.3` the mantissa
/// `2.9999999999999996` instead of `3.0`.
fn standard_form(r: f64) -> Result<(f64, i64), SemanticError> {
    // A real's exact expansion has at most 767 significant digits, so this precision prints
    // every digit and Rust's exact formatting fills the rest with zeros.
    let exact = format!("{:.1100e}", r.abs());
    let (digits, exponent) = exact.split_once('e').ok_or(SemanticError::InvalidState)?;
    let mantissa: f64 = digits.parse().map_err(|_| SemanticError::InvalidState)?;
    let exponent = exponent.parse().map_err(|_| SemanticError::InvalidState)?;
    Ok((mantissa.copysign(r), exponent))
}

/// The exact value of a positive decimal number. Fields are compared in order, so for two
/// nonzero numbers the one with the higher order is larger, and digits break a tie.
#[derive(PartialEq, PartialOrd)]
struct Decimal {
    /// The power of ten of the first digit: the exponent in standard form.
    order: i64,
    /// The significant digits, with no leading or trailing zeros. Empty for zero.
    digits: Vec<u8>,
}

impl Decimal {
    fn of_real(r: f64) -> Result<Decimal, SemanticError> {
        let exact = format!("{:.1100e}", r.abs());
        let (mantissa, exponent) = exact.split_once('e').ok_or(SemanticError::InvalidState)?;
        let mut digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
        while digits.last() == Some(&b'0') {
            digits.pop();
        }
        let order = exponent.parse().map_err(|_| SemanticError::InvalidState)?;
        Ok(Decimal { order, digits })
    }

    /// The exact value of an unsigned real or integer literal, or `None` if `bytes` isn't one.
    fn of_literal(bytes: &[u8]) -> Option<Decimal> {
        let (mantissa, exponent) = match bytes.iter().position(|&b| b == b'e' || b == b'E') {
            Some(mark) => (&bytes[..mark], Some(&bytes[mark + 1..])),
            None => (bytes, None),
        };
        let (whole, fraction) = match mantissa.iter().position(|&b| b == b'.') {
            Some(period) => (&mantissa[..period], &mantissa[period + 1..]),
            None => (mantissa, &[][..]),
        };
        let all_digits = |part: &[u8]| part.iter().all(u8::is_ascii_digit);
        if whole.len() + fraction.len() == 0 || !all_digits(whole) || !all_digits(fraction) {
            return None;
        }
        let exponent = match exponent {
            Some(exponent) => literal_exponent(exponent)?,
            None => 0,
        };
        let leading_zeros = whole
            .iter()
            .chain(fraction)
            .take_while(|&&b| b == b'0')
            .count();
        let mut digits: Vec<u8> = whole
            .iter()
            .chain(fraction)
            .skip(leading_zeros)
            .copied()
            .collect();
        while digits.last() == Some(&b'0') {
            digits.pop();
        }
        // The string's length bounds the first digit's place, so only the exponent can saturate.
        let place = whole.len() as i64 - 1 - leading_zeros as i64;
        let order = if digits.is_empty() {
            0
        } else {
            place.saturating_add(exponent)
        };
        Some(Decimal { order, digits })
    }

    /// Round a nonzero decimal to the nearest real. Rust's parser saturates the exponent of a
    /// literal with a very long mantissa, so the digits are read back at their own order.
    fn to_real(&self) -> Result<f64, SemanticError> {
        let (first, rest) = self
            .digits
            .split_first()
            .ok_or(SemanticError::InvalidState)?;
        let rest = std::str::from_utf8(rest).map_err(|_| SemanticError::InvalidState)?;
        format!("{}.{rest}e{}", char::from(*first), self.order)
            .parse()
            .map_err(|_| SemanticError::InvalidState)
    }
}

/// A literal's exponent, saturated far beyond the range of reals, or `None` if it isn't one.
fn literal_exponent(bytes: &[u8]) -> Option<i64> {
    let (negative, digits) = split_sign(bytes);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let magnitude = digits.iter().fold(0i64, |magnitude, &digit| {
        magnitude
            .saturating_mul(10)
            .saturating_add(i64::from(digit - b'0'))
    });
    Some(if negative { -magnitude } else { magnitude })
}

fn split_sign(bytes: &[u8]) -> (bool, &[u8]) {
    match bytes {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, bytes),
    }
}

/// `real$parse`, as libcluck implements it: both signals are decided by the literal's exact
/// value, so a literal just outside the range that would round onto an edge still signals.
fn real_parse(bytes: &[u8]) -> Result<f64, SemanticError> {
    let (negative, unsigned) = split_sign(bytes);
    let exact = Decimal::of_literal(unsigned).ok_or_else(|| signal("real$parse", "bad_format"))?;
    let magnitude = if exact.digits.is_empty() {
        0.0
    } else if exact > Decimal::of_real(f64::MAX)? {
        return Err(signal("real$parse", "overflow"));
    } else if exact < Decimal::of_real(f64::MIN_POSITIVE)? {
        return Err(signal("real$parse", "underflow"));
    } else {
        exact.to_real()?
    };
    Ok(if negative { -magnitude } else { magnitude })
}

/// libcluck's `Max_width`: the most mantissa digits a real's shortest literal needs.
const MAX_WIDTH: i64 = 17;

/// `real$unparse`, as libcluck implements it. CLU has one zero, so `-0.0` is written as `0.`.
fn real_unparse(r: f64) -> Result<String, SemanticError> {
    if !r.is_finite() {
        return Err(SemanticError::InvalidState);
    }
    let sign = if r < 0.0 { "-" } else { "" };
    let magnitude = r.abs();
    let int_limit = 2f64.powi(63);
    if magnitude.trunc() == magnitude
        && (magnitude < int_limit || (magnitude == int_limit && r < 0.0))
    {
        return Ok(format!("{sign}{}.", magnitude as u64));
    }
    let literal = shortest_digits(magnitude);
    let (mantissa, exponent) = literal.split_once('e').ok_or(SemanticError::InvalidState)?;
    let digits = mantissa.replace('.', "");
    let exponent: i64 = exponent.parse().map_err(|_| SemanticError::InvalidState)?;
    if (-1..MAX_WIDTH).contains(&exponent) {
        // A non-integral real's shortest digits always reach past its integer part.
        let (whole, fraction) = digits
            .split_at_checked((exponent + 1) as usize)
            .ok_or(SemanticError::InvalidState)?;
        Ok(format!("{sign}{whole}.{fraction}"))
    } else {
        let (first, rest) = digits.split_at(1);
        let exponent_sign = if exponent < 0 { "-" } else { "" };
        Ok(format!(
            "{sign}{first}.{rest}e{exponent_sign}{:03}",
            exponent.abs()
        ))
    }
}

/// The shortest digits that read back as `magnitude`, in Rust's `{:e}` form, chosen as libcluck's
/// `to_chars` chooses them: of two equally short literals, the nearer, with a tie broken to even.
/// Rust's shortest form can pick the other one, such as `1000000000000000.3` for
/// `1000000000000000.25`, so the exact value is rounded to the same number of digits. That
/// nearest literal is kept unless it doesn't read back, when the other is the only choice.
fn shortest_digits(magnitude: f64) -> String {
    let shortest = format!("{magnitude:e}");
    let width = shortest
        .bytes()
        .take_while(|&b| b != b'e')
        .filter(u8::is_ascii_digit)
        .count();
    let nearest = format!("{magnitude:.*e}", width.saturating_sub(1));
    if nearest.parse() == Ok(magnitude) {
        nearest
    } else {
        shortest
    }
}

fn byte_count(count: usize) -> Result<i64, SemanticError> {
    i64::try_from(count).map_err(|_| SemanticError::InvalidState)
}

fn string_fetch(bytes: &[u8], index: i64) -> Result<CluChar, SemanticError> {
    usize::try_from(index)
        .ok()
        .and_then(|index| index.checked_sub(1))
        .and_then(|position| bytes.get(position))
        .map(|&byte| CluChar(byte))
        .ok_or_else(|| signal("string$fetch", "bounds"))
}

fn string_suffix_start(bytes: &[u8], index: i64, op: &str) -> Result<usize, SemanticError> {
    usize::try_from(index)
        .ok()
        .and_then(|index| index.checked_sub(1))
        .filter(|&start| start <= bytes.len())
        .ok_or_else(|| signal(op, "bounds"))
}

fn string_concat(a: &[u8], b: &[u8], op: &str) -> Result<CluString, SemanticError> {
    let total = a
        .len()
        .checked_add(b.len())
        .ok_or_else(|| signal(op, "failure"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(total)
        .map_err(|_| signal(op, "failure"))?;
    bytes.extend_from_slice(a);
    bytes.extend_from_slice(b);
    Ok(CluString::from(bytes))
}

fn string_rest(bytes: &[u8], index: i64) -> Result<&[u8], SemanticError> {
    let start = string_suffix_start(bytes, index, "string$rest")?;
    Ok(&bytes[start..])
}

fn string_substr(bytes: &[u8], index: i64, count: i64) -> Result<&[u8], SemanticError> {
    let start = string_suffix_start(bytes, index, "string$substr")?;
    if count < 0 {
        return Err(signal("string$substr", "negative_size"));
    }
    let available = bytes.len() - start;
    let len = (count as u64).min(available as u64) as usize;
    Ok(&bytes[start..start + len])
}

/// The least 1-based index at which `pattern` occurs in `bytes`, or 0.
fn string_index(pattern: &[u8], bytes: &[u8]) -> Result<i64, SemanticError> {
    if pattern.is_empty() {
        return Ok(1);
    }
    match bytes
        .windows(pattern.len())
        .position(|window| window == pattern)
    {
        Some(position) => byte_count(position + 1),
        None => Ok(0),
    }
}

fn signal(op: &str, condition: &str) -> SemanticError {
    SemanticError::ConstantEvaluation(format!("{op} signals {condition}"))
}

fn int_op_name(op: IntOp) -> &'static str {
    match op {
        IntOp::Add => "int$add",
        IntOp::Sub => "int$sub",
        IntOp::Mul => "int$mul",
        IntOp::Minus => "int$minus",
        IntOp::Div => "int$div",
        IntOp::Mod => "int$mod",
        IntOp::Power => "int$power",
        IntOp::Lt => "int$lt",
        IntOp::Le => "int$le",
        IntOp::Ge => "int$ge",
        IntOp::Gt => "int$gt",
        IntOp::Equal => "int$equal",
        IntOp::Copy => "int$copy",
    }
}

/// Apply an int operation as code generation does, reporting each signal as an error.
fn apply_int(op: IntOp, args: &[i64]) -> Result<ConstValue, SemanticError> {
    let name = int_op_name(op);
    let overflow = || signal(name, "overflow");
    let zero_divide = || signal(name, "zero_divide");
    let int = |result: Option<i64>| result.map(ConstValue::Int).ok_or_else(overflow);
    match (op, args) {
        (IntOp::Add, &[a, b]) => int(a.checked_add(b)),
        (IntOp::Sub, &[a, b]) => int(a.checked_sub(b)),
        (IntOp::Mul, &[a, b]) => int(a.checked_mul(b)),
        (IntOp::Minus, &[a]) => int(a.checked_neg()),
        (IntOp::Div, &[_, 0]) | (IntOp::Mod, &[_, 0]) => Err(zero_divide()),
        (IntOp::Div, &[a, b]) => int(a.checked_div_euclid(b)),
        // Every int is a multiple of -1, and `rem_euclid` would overflow for `int_min`.
        (IntOp::Mod, &[_, -1]) => Ok(ConstValue::Int(0)),
        (IntOp::Mod, &[a, b]) => Ok(ConstValue::Int(a.rem_euclid(b))),
        (IntOp::Power, &[_, b]) if b < 0 => Err(signal(name, "negative_exponent")),
        (IntOp::Power, &[a, b]) => int(int_power(a, b)),
        (IntOp::Lt, &[a, b]) => Ok(ConstValue::Bool(a < b)),
        (IntOp::Le, &[a, b]) => Ok(ConstValue::Bool(a <= b)),
        (IntOp::Ge, &[a, b]) => Ok(ConstValue::Bool(a >= b)),
        (IntOp::Gt, &[a, b]) => Ok(ConstValue::Bool(a > b)),
        (IntOp::Equal, &[a, b]) => Ok(ConstValue::Bool(a == b)),
        (IntOp::Copy, &[a]) => Ok(ConstValue::Int(a)),
        _ => Err(SemanticError::InvalidState),
    }
}

/// Exponentiation by squaring, as `int_ops::power` emits it: only products that are used are
/// checked, so `2 ** 62` and `(-2) ** 63` fit although the next square of the factor wouldn't.
fn int_power(base: i64, exponent: i64) -> Option<i64> {
    let mut result: i64 = 1;
    let mut factor = base;
    let mut remaining = exponent;
    while remaining != 0 {
        if remaining & 1 != 0 {
            result = result.checked_mul(factor)?;
        }
        remaining >>= 1;
        if remaining != 0 {
            factor = factor.checked_mul(factor)?;
        }
    }
    Some(result)
}

/// `int$parse`, as libcluck implements it: the whole string is checked for `bad_format` before
/// any digit can signal `overflow`.
fn int_parse(bytes: &[u8]) -> Result<i64, SemanticError> {
    let (negative, digits) = split_sign(bytes);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(signal("int$parse", "bad_format"));
    }
    let limit = i64::MAX.unsigned_abs() + u64::from(negative);
    let mut magnitude: u64 = 0;
    for &digit in digits {
        let digit = u64::from(digit - b'0');
        if magnitude > (limit - digit) / 10 {
            return Err(signal("int$parse", "overflow"));
        }
        magnitude = magnitude * 10 + digit;
    }
    Ok(if negative {
        0u64.wrapping_sub(magnitude) as i64
    } else {
        magnitude as i64
    })
}

/// The operands of a real operation, for telling whether an exact result that rounds onto
/// `Real_Max` or `Real_Min` is outside the range, as code generation does.
#[derive(Clone, Copy)]
enum Exact {
    Sum(f64, f64),
    Product(f64, f64),
    Quotient(f64, f64),
    /// The C library's pow isn't exact, so its result can't place the exact power.
    Unknown,
}

impl Exact {
    fn beyond_max(self) -> bool {
        match self {
            // The magnitudes add only when the signs match. Then Real_Max - hi is exact whenever
            // hi is at least half of Real_Max, and the sum is below Real_Max otherwise.
            Exact::Sum(a, b) => {
                let (hi, lo) = (a.abs().max(b.abs()), a.abs().min(b.abs()));
                a.is_sign_negative() == b.is_sign_negative() && lo > f64::MAX - hi
            }
            // Each fma computes how far the exact result is inside the edge, rounding once. That's
            // negative outside the range, and rounding keeps the sign even when it rounds to -0.
            // An exact zero is +0.
            Exact::Product(a, b) => (-a.abs()).mul_add(b.abs(), f64::MAX).is_sign_negative(),
            // A quotient of reals can't round down onto Real_Max from outside the range.
            Exact::Quotient(..) | Exact::Unknown => false,
        }
    }

    fn below_min(self) -> bool {
        match self {
            Exact::Product(a, b) => a
                .abs()
                .mul_add(b.abs(), -f64::MIN_POSITIVE)
                .is_sign_negative(),
            Exact::Quotient(a, b) => (-f64::MIN_POSITIVE)
                .mul_add(b.abs(), a.abs())
                .is_sign_negative(),
            // A sum of reals is a multiple of the least subnormal, so one below Real_Min is exact.
            Exact::Sum(..) | Exact::Unknown => false,
        }
    }
}

/// Check a real operation's result as code generation does. `nonzero` says whether the exact
/// result is nonzero, so a zero result means it underflowed.
fn real_result(
    name: &str,
    result: f64,
    nonzero: bool,
    exact: Exact,
) -> Result<ConstValue, SemanticError> {
    if result.is_nan() {
        Err(SemanticError::ConstantEvaluation(format!(
            "{name} has no defined result"
        )))
    } else if result.is_infinite() || (result.abs() == f64::MAX && exact.beyond_max()) {
        Err(signal(name, "overflow"))
    } else if result.is_subnormal()
        || (nonzero && result == 0.0)
        || (result.abs() == f64::MIN_POSITIVE && exact.below_min())
    {
        Err(signal(name, "underflow"))
    } else {
        Ok(ConstValue::Real(result))
    }
}

fn real_op_name(op: RealOp) -> &'static str {
    match op {
        RealOp::Add => "real$add",
        RealOp::Sub => "real$sub",
        RealOp::Mul => "real$mul",
        RealOp::Minus => "real$minus",
        RealOp::Div => "real$div",
        RealOp::Power => "real$power",
        RealOp::I2r => "real$i2r",
        RealOp::R2i => "real$r2i",
        RealOp::Trunc => "real$trunc",
        RealOp::Lt => "real$lt",
        RealOp::Le => "real$le",
        RealOp::Ge => "real$ge",
        RealOp::Gt => "real$gt",
        RealOp::Equal => "real$equal",
        RealOp::Copy => "real$copy",
    }
}

/// Apply a real operation as code generation does, reporting each signal as an error.
fn apply_real(op: RealOp, args: &[ConstValue]) -> Result<ConstValue, SemanticError> {
    use ConstValue::{Bool, Int, Real};
    let name = real_op_name(op);
    match (op, args) {
        (RealOp::Add, &[Real(a), Real(b)]) => real_result(name, a + b, false, Exact::Sum(a, b)),
        (RealOp::Sub, &[Real(a), Real(b)]) => real_result(name, a - b, false, Exact::Sum(a, -b)),
        (RealOp::Mul, &[Real(a), Real(b)]) => {
            real_result(name, a * b, a != 0.0 && b != 0.0, Exact::Product(a, b))
        }
        (RealOp::Minus, &[Real(a)]) => Ok(Real(-a)),
        (RealOp::Div, &[Real(_), Real(0.0)]) => Err(signal(name, "zero_divide")),
        (RealOp::Div, &[Real(a), Real(b)]) => {
            real_result(name, a / b, a != 0.0, Exact::Quotient(a, b))
        }
        (RealOp::Power, &[Real(a), Real(b)]) if a == 0.0 && b < 0.0 => {
            Err(signal(name, "zero_divide"))
        }
        (RealOp::Power, &[Real(a), Real(b)]) if a < 0.0 && b.fract() != 0.0 => {
            Err(signal(name, "complex_result"))
        }
        (RealOp::Power, &[Real(a), Real(b)]) => {
            real_result(name, a.powf(b), a != 0.0, Exact::Unknown)
        }
        // Every int is within Real_Max, so i2r never signals overflow.
        (RealOp::I2r, &[Int(i)]) => Ok(Real(i as f64)),
        (RealOp::R2i, &[Real(r)]) => real_to_int(name, round_half_toward_zero(r)),
        (RealOp::Trunc, &[Real(r)]) => real_to_int(name, r.trunc()),
        (RealOp::Lt, &[Real(a), Real(b)]) => Ok(Bool(a < b)),
        (RealOp::Le, &[Real(a), Real(b)]) => Ok(Bool(a <= b)),
        (RealOp::Ge, &[Real(a), Real(b)]) => Ok(Bool(a >= b)),
        (RealOp::Gt, &[Real(a), Real(b)]) => Ok(Bool(a > b)),
        (RealOp::Equal, &[Real(a), Real(b)]) => Ok(Bool(a == b)),
        (RealOp::Copy, &[Real(a)]) => Ok(Real(a)),
        _ => Err(SemanticError::InvalidState),
    }
}

/// `r2i` rounds to the nearest int, and toward zero when `r` is halfway between two.
fn round_half_toward_zero(r: f64) -> f64 {
    let truncated = r.trunc();
    // Subtracting the integer part is exact, so this compares the true fraction.
    if (r - truncated).abs() > 0.5 {
        truncated + r.signum()
    } else {
        truncated
    }
}

/// Convert an integral real to an int, or signal `overflow` if it's outside the int range.
fn real_to_int(name: &str, integral: f64) -> Result<ConstValue, SemanticError> {
    // -2^63 is the least int, and 2^63 is one more than the greatest. Both are exact reals.
    let least = i64::MIN as f64;
    if (least..-least).contains(&integral) {
        Ok(ConstValue::Int(integral as i64))
    } else {
        Err(signal(name, "overflow"))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use super::{
        apply_int, collect_references, evaluate_equates, int_parse, real_parse, ConstValue,
        EquateValue, IntOp,
    };
    use crate::lex::CluString;
    use crate::parser::ast::{BinaryOp, Constant, Equate, Expression, Primary, Spanned, TypeSpec};
    use crate::semantic::{analyzer::Analyzer, library::Library, sem_tree};
    use crate::testing::utils::{analyze_str, parse_str};

    fn int(op: IntOp, args: &[i64]) -> Option<i64> {
        match apply_int(op, args) {
            Ok(ConstValue::Int(i)) => Some(i),
            _ => None,
        }
    }

    #[test]
    fn int_boundaries_match_code_generation() {
        assert_eq!(int(IntOp::Div, &[-7, 2]), Some(-4));
        assert_eq!(int(IntOp::Div, &[-7, -2]), Some(4));
        assert_eq!(int(IntOp::Div, &[i64::MIN, -1]), None);
        assert_eq!(int(IntOp::Mod, &[-7, 2]), Some(1));
        assert_eq!(int(IntOp::Mod, &[-7, -2]), Some(1));
        assert_eq!(int(IntOp::Mod, &[i64::MIN, -1]), Some(0));
        assert_eq!(int(IntOp::Div, &[7, -2]), Some(-3));
        assert_eq!(int(IntOp::Mod, &[7, -2]), Some(1));
        assert_eq!(int(IntOp::Div, &[-1, i64::MIN]), Some(1));
        assert_eq!(int(IntOp::Mod, &[-1, i64::MIN]), Some(i64::MAX));
        assert_eq!(int(IntOp::Minus, &[i64::MIN]), None);
        assert_eq!(int(IntOp::Power, &[-2, 63]), Some(i64::MIN));
        assert_eq!(int(IntOp::Power, &[2, 62]), Some(1 << 62));
        assert_eq!(int(IntOp::Power, &[2, 63]), None);
        assert_eq!(int(IntOp::Power, &[0, 0]), Some(1));
        assert_eq!(int(IntOp::Power, &[0, i64::MAX]), Some(0));
        assert_eq!(int(IntOp::Power, &[1, i64::MAX]), Some(1));
        assert_eq!(int(IntOp::Power, &[-1, i64::MAX]), Some(-1));
        assert_eq!(int(IntOp::Power, &[-1, i64::MAX - 1]), Some(1));
    }

    #[test]
    fn equates_signal_as_the_runtime_would() {
        let cases = [
            ("9223372036854775807 + 1", "int$add signals overflow"),
            ("1 // 0", "int$mod signals zero_divide"),
            ("2 ** 63", "int$power signals overflow"),
            ("2 ** -1", "int$power signals negative_exponent"),
            (r#"int$parse("abc")"#, "int$parse signals bad_format"),
            ("char$i2c(256)", "char$i2c signals illegal_char"),
            ("char$i2c(-1)", "char$i2c signals illegal_char"),
            ("1.0 / 0.0", "real$div signals zero_divide"),
            ("1.0e-200 * 1.0e-200", "real$mul signals underflow"),
            // A result that rounds onto Real_Max or Real_Min is still out of range when the
            // exact result is.
            ("1.7976931348623157e308 + 1.0", "real$add signals overflow"),
            (
                "1.7976931348623155e308 + 1.9958403095347203e292",
                "real$add signals overflow",
            ),
            ("-1.7976931348623157e308 - 1.0", "real$sub signals overflow"),
            ("1.1 * 1.6342664862384688e308", "real$mul signals overflow"),
            (
                "0.51 * 4.362889918641571e-308",
                "real$mul signals underflow",
            ),
            (
                "4.4501477170144023e-308 / 2.0",
                "real$div signals underflow",
            ),
            (
                r#"real$parse("1.7976931348623158e308")"#,
                "real$parse signals overflow",
            ),
            (
                r#"real$parse("-2.2250738585072013e-308")"#,
                "real$parse signals underflow",
            ),
            (r#"real$parse("1.5e")"#, "real$parse signals bad_format"),
            (
                "real$r2i(9223372036854775808.0)",
                "real$r2i signals overflow",
            ),
            ("real$exponent(0.0)", "real$exponent signals undefined"),
            ("(-1.0) ** 0.5", "real$power signals complex_result"),
            ("0.0 ** -1.0", "real$power signals zero_divide"),
            (r#""abc"[4]"#, "string$fetch signals bounds"),
            (r#"string$fetch("abc", 0)"#, "string$fetch signals bounds"),
            (r#"string$rest("ab", 4)"#, "string$rest signals bounds"),
            (r#"string$rest("ab", 0)"#, "string$rest signals bounds"),
            (
                r#"string$substr("ab", 4, 0)"#,
                "string$substr signals bounds",
            ),
            (
                r#"string$substr("ab", 0, 1)"#,
                "string$substr signals bounds",
            ),
            // The start is checked before the size.
            (
                r#"string$substr("ab", 0, -1)"#,
                "string$substr signals bounds",
            ),
            (
                r#"string$substr("ab", 3, -1)"#,
                "string$substr signals negative_size",
            ),
            ("sequence[int]$e2s(1)[2]", "sequence$fetch signals bounds"),
            (
                "sequence[int]$fetch(sequence[int]$e2s(1), 0)",
                "sequence$fetch signals bounds",
            ),
            (
                "sequence[int]$bottom(sequence[int]$new())",
                "sequence$bottom signals bounds",
            ),
            (
                "sequence[int]$top(sequence[int]$new())",
                "sequence$top signals bounds",
            ),
            (
                "sequence[int]$remh(sequence[int]$new())",
                "sequence$remh signals bounds",
            ),
            (
                "sequence[int]$reml(sequence[int]$new())",
                "sequence$reml signals bounds",
            ),
            (
                "sequence[int]$replace(sequence[int]$e2s(1), 2, 0)",
                "sequence$replace signals bounds",
            ),
            (
                "sequence[int]$fill(-1, 0)",
                "sequence$fill signals negative_size",
            ),
            (
                "sequence[int]$subseq(sequence[int]$e2s(1), 3, 0)",
                "sequence$subseq signals bounds",
            ),
            (
                "sequence[int]$subseq(sequence[int]$e2s(1), -9223372036854775807 - 1, 0)",
                "sequence$subseq signals bounds",
            ),
            // The start is checked before the size.
            (
                "sequence[int]$subseq(sequence[int]$e2s(1), 0, -1)",
                "sequence$subseq signals bounds",
            ),
            (
                "sequence[int]$subseq(sequence[int]$e2s(1), 2, -1)",
                "sequence$subseq signals negative_size",
            ),
        ];
        for (expression, signal) in cases {
            let src = format!("start_up = proc()\n    e = {expression}\nend start_up");
            let error = analyze_str(&src)
                .0
                .expect_err(&format!("{expression} should signal"));
            assert_eq!(
                error.to_string(),
                format!("constant evaluation failed: {signal}"),
                "{expression}"
            );
        }
    }

    #[test]
    fn constant_expansion_counts_sequence_elements_struct_fields_and_oneof_constructors() {
        let fits = [
            "sequence[int]$fill(65536, 0)",
            "oneof[s: sequence[int]]$make_s(sequence[int]$fill(65535, 0))",
            "sequence[oneof[n: int]]$fill(32768, oneof[n: int]$make_n(0))",
            "sequence[sequence[int]]$fill(255, sequence[int]$fill(256, 0))",
            "struct[a, b: sequence[int]]${a, b: sequence[int]$fill(32767, 0)}",
        ];
        let too_large = [
            "sequence[int]$fill(65537, 0)",
            "false cor sequence[proctype (bool) returns (bool)]$fill(65537, bool$not)[1](true)",
            "oneof[s: sequence[int]]$make_s(sequence[int]$fill(65536, 0))",
            "sequence[oneof[n: int]]$fill(32769, oneof[n: int]$make_n(0))",
            "sequence[oneof[v: oneof[n: int]]]$fill(32768, \
             oneof[v: oneof[n: int]]$make_v(oneof[n: int]$make_n(0)))",
            "sequence[int]$fill(9223372036854775807, 0)",
            "sequence[sequence[int]]$fill(300, sequence[int]$fill(300, 0))",
            "sequence[int]$addh(sequence[int]$fill(65536, 0), 1)",
            "sequence[int]$fill(65536, 0) || sequence[int]$e2s(1)",
            "sequence[sequence[int]]$[sequence[int]$fill(65536, 0), sequence[int]$new()]",
            "struct[a, b: sequence[int]]${a, b: sequence[int]$fill(32768, 0)}",
        ];
        let analyze = |expression: &str| {
            analyze_str(&format!(
                "start_up = proc()\n    e = {expression}\nend start_up"
            ))
            .0
        };
        for expression in fits {
            assert!(analyze(expression).is_ok(), "{expression}");
        }
        for expression in too_large {
            let error = analyze(expression).expect_err(expression);
            assert_eq!(
                error.to_string(),
                "constant evaluation failed: expansion exceeds 65536 sequence elements, struct fields and oneof constructors combined",
                "{expression}"
            );
        }
    }

    #[test]
    fn constant_nesting_counts_sequences_structs_and_oneofs_across_equates() {
        let mut src = String::from("start_up = proc()\nt1 = sequence[int]\nv1 = t1$new()\n");
        for i in 2..=64 {
            let prev = i - 1;
            if i % 2 == 0 {
                src.push_str(&format!(
                    "t{i} = sequence[t{prev}]\nv{i} = t{i}$[v{prev}]\n"
                ));
            } else {
                src.push_str(&format!(
                    "t{i} = oneof[n: t{prev}]\nv{i} = t{i}$make_n(v{prev})\n"
                ));
            }
        }
        let analyze = |body: &str| analyze_str(&format!("{src}{body}\nend start_up")).0;
        analyze("x: t64 := v64").unwrap();
        analyze("x = sequence[t64]$fill(0, v64)").unwrap();
        for body in [
            "x = oneof[n: t64]$make_n(v64)",
            "x = sequence[t64]$[v64]",
            "x = struct[n: t64]${n: v64}",
            "x = sequence[t64]$fill(1, v64)",
            "x = sequence[t64]$e2s(v64)",
            "x = sequence[t64]$addh(sequence[t64]$new(), v64)",
        ] {
            assert_eq!(
                analyze(body).unwrap_err().to_string(),
                "constant evaluation failed: constant nesting exceeds 64 levels of sequence, struct and oneof values"
            );
        }
    }

    #[test]
    fn nested_skipped_calls_evaluate_each_actual_once() {
        // Each repeated visit to a target would at least double the work per level, so at this
        // depth a regression never finishes.
        const DEPTH: usize = 24;
        // A signal can stop the first visit to the target before or after it reaches `g`.
        for (before, after) in [("", ", x: 1"), ("", ", x: 1 / 0"), ("x: 1 / 0, ", "")] {
            let nested = (0..DEPTH).fold("true".to_owned(), |inner, _| {
                format!("true cor h${{{before}f: bool$not, g: gen[{inner}]{after}}}.f(false)")
            });
            let (module, _) = analyze_str(&format!(
                "h = struct[f: proctype (bool) returns (bool), g: proctype (int) returns (int), \
                 x: int]\n\
                 ok = {nested}\n\
                 gen = proc [b: bool] (i: int) returns (int)\nreturn (i)\nend gen"
            ));
            module.unwrap();
        }
    }

    #[test]
    fn real_parse_reads_long_literals_at_their_own_order() {
        // Too long for a fixture: Rust's own parser reads this exact 1.0 as infinity.
        let literal = format!("1{}e-655360", "0".repeat(655_360));
        assert_eq!(real_parse(literal.as_bytes()).ok(), Some(1.0));
    }

    #[test]
    fn int_parse_matches_the_runtime() {
        assert_eq!(int_parse(b"-9223372036854775808").ok(), Some(i64::MIN));
        assert_eq!(int_parse(b"+9223372036854775807").ok(), Some(i64::MAX));
        assert!(int_parse(b"9223372036854775808").is_err());
        assert!(int_parse(b"-9223372036854775809").is_err());
        assert_eq!(int_parse(b"-0").ok(), Some(0));
        assert_eq!(int_parse(b"+0").ok(), Some(0));
        assert!(int_parse(b"").is_err());
        assert!(int_parse(b"-").is_err());
        let bad_format = int_parse(b"99999999999999999999x").unwrap_err();
        assert_eq!(
            bad_format.to_string(),
            "constant evaluation failed: int$parse signals bad_format"
        );
    }

    #[test]
    fn sequence_aliases_share_their_elements() {
        let module = parse_str(
            "a = sequence[int]$fill(65536, 0)\nb = a\nc = b\nstart_up = proc()\nend start_up",
        );
        let lib = Library::new();
        let analyzer = Analyzer::new("test", &lib);
        let values = evaluate_equates(&analyzer, &module.equates[0].equates).unwrap();
        let elems: Vec<_> = values
            .iter()
            .map(|(_, value)| match value {
                EquateValue::Constant(ConstValue::Sequence { elems, .. }) => Arc::clone(elems),
                other => panic!("expected a sequence, got {other:?}"),
            })
            .collect();
        assert!(Arc::ptr_eq(&elems[0], &elems[1]));
        assert!(Arc::ptr_eq(&elems[0], &elems[2]));
    }

    #[test]
    fn long_forward_reference_chain_does_not_overflow_the_stack() {
        const LENGTH: usize = 5000;
        let equate = |i: usize, value: Primary| {
            Spanned::new(
                Equate {
                    name: format!("a{i}"),
                    value: Constant::Expression(Spanned::new(Expression::Primary(value), None)),
                },
                None,
            )
        };
        let mut equates: Vec<_> = (0..LENGTH)
            .map(|i| equate(i, Primary::Identifier(format!("a{}", i + 1))))
            .collect();
        equates.push(equate(LENGTH, Primary::IntLiteral(1)));

        let lib = Library::new();
        let analyzer = Analyzer::new("test", &lib);
        let values = evaluate_equates(&analyzer, &equates).unwrap();
        assert_eq!(values.len(), LENGTH + 1);
        assert!(values
            .iter()
            .all(|(_, value)| *value == EquateValue::Constant(ConstValue::Int(1))));
        assert_eq!(values[0].0, "a0");
    }

    #[test]
    fn real_literals_reject_nonzero_underflow_to_zero_and_allow_actual_zeros() {
        for ok_literal in ["0.0", ".0", "0.0e-400", "0.0e400", "00.00e-999"] {
            let src =
                format!("start_up = proc ()\n  z = {ok_literal}\n  r: real := z\nend start_up\n");
            let (module, _) = analyze_str(&src);
            assert!(
                module.is_ok(),
                "expected {ok_literal} to succeed: {module:?}"
            );
        }
        for bad_literal in ["1.0e-400", "0.0001e-350", "1e-310"] {
            let src =
                format!("start_up = proc ()\n  z = {bad_literal}\n  r: real := z\nend start_up\n");
            let (module, _) = analyze_str(&src);
            let err = module.expect_err(&format!("expected {bad_literal} to underflow"));
            assert_eq!(err.to_string(), "real literal underflows");
        }
    }

    #[test]
    fn collect_references_visits_nested_type_arguments_once() {
        let mut expr = Spanned::new(Expression::Primary(Primary::Identifier("x".into())), None);
        for _ in 0..10 {
            let typ = TypeSpec::Instance(
                "box".into(),
                vec![Spanned::new(Constant::Expression(expr), None)],
            );
            expr = Spanned::new(
                Expression::Primary(Primary::TypeOperation {
                    typ,
                    name: "g".into(),
                    parameters: vec![],
                }),
                None,
            );
        }
        let mut found = vec![];
        collect_references(&expr, &|name| (name == "x").then_some(0), &mut found);
        assert_eq!(found, vec![(0, None)]);
    }

    #[test]
    fn collect_references_handles_deep_expressions_in_source_order() {
        const DEPTH: usize = 20_000;
        let ident = |name: &str| {
            Spanned::new(
                Expression::Primary(Primary::Identifier(name.to_owned())),
                None,
            )
        };
        let mut expr = ident("a");
        for _ in 0..DEPTH {
            expr = Spanned::new(
                Expression::BinaryExp {
                    op: BinaryOp::Add,
                    left: Box::new(expr),
                    right: Box::new(Spanned::new(
                        Expression::Primary(Primary::IntLiteral(1)),
                        None,
                    )),
                },
                None,
            );
        }
        expr = Spanned::new(
            Expression::Primary(Primary::Invocation {
                target: Box::new(Primary::TypeOperation {
                    typ: TypeSpec::Int,
                    name: "add".to_owned(),
                    parameters: vec![],
                }),
                args: vec![expr, ident("b")],
            }),
            None,
        );

        let index = HashMap::from([("a", 0), ("b", 1)]);
        let mut found = vec![];
        collect_references(&expr, &|name| index.get(name).copied(), &mut found);
        assert_eq!(found, vec![(0, None), (1, None)]);

        // Unwind the synthetic deep tree iteratively so dropping it doesn't overflow the stack.
        let mut to_drop = vec![expr];
        while let Some(node) = to_drop.pop() {
            match node.node {
                Expression::BinaryExp { left, right, .. } => {
                    to_drop.push(*left);
                    to_drop.push(*right);
                }
                Expression::UnaryExp { exp, .. } => to_drop.push(*exp),
                Expression::Primary(Primary::Invocation { args, .. }) => to_drop.extend(args),
                Expression::Primary(_) => {}
            }
        }
    }

    #[test]
    fn string_equate_aliases_share_immutable_storage() {
        let ast = parse_str(
            "start_up = proc ()\n  a = \"hi\\000\\377\"\n  b = a\n  c = b\n  s: string := c\nend start_up\n",
        );
        let crate::parser::ast::TopLevelItem::Procedure(proc) = &ast.components[0].node else {
            panic!("expected a procedure");
        };
        let lib = Library::new();
        let analyzer = Analyzer::new("test", &lib);
        let values = evaluate_equates(&analyzer, &proc.body.equates).unwrap();
        let [(_, EquateValue::Constant(ConstValue::String(a))), (_, EquateValue::Constant(ConstValue::String(b))), (_, EquateValue::Constant(ConstValue::String(c)))] =
            values.as_slice()
        else {
            panic!("expected three string equates");
        };
        assert_eq!(a, &CluString::from(&b"hi\x00\xff"[..]));
        assert!(Arc::ptr_eq(&a.0, &b.0));
        assert!(Arc::ptr_eq(&a.0, &c.0));
        let sem_tree::Expression::Primary(sem_tree::Primary::StringLiteral(literal)) =
            ConstValue::String(c.clone()).to_expression().exp
        else {
            panic!("expected string literal primary");
        };
        assert!(Arc::ptr_eq(&a.0, &literal.0));
        assert_eq!(&*literal.0, b"hi\x00\xff");
    }

    #[test]
    fn equal_operand_comparisons_distinguish_strict_and_non_strict_operators() {
        let cases = [
            ("lt", "3 < 3", false),
            ("le", "3 <= 3", true),
            ("not_lt", "3 ~< 3", true),
            ("not_le", "3 ~<= 3", false),
            ("gt", "3 > 3", false),
            ("ge", "3 >= 3", true),
            ("not_gt", "3 ~> 3", true),
            ("not_ge", "3 ~>= 3", false),
            ("eq", "3 = 3", true),
            ("ne", "3 ~= 3", false),
        ];

        let mut src = String::from("start_up = proc ()\n");
        for (name, expr, _) in cases {
            src.push_str(&format!("  {name} = {expr}\n"));
        }
        src.push_str("end start_up\n");

        let ast = parse_str(&src);
        let crate::parser::ast::TopLevelItem::Procedure(proc) = &ast.components[0].node else {
            panic!("expected a procedure");
        };
        let lib = Library::new();
        let analyzer = Analyzer::new("test", &lib);
        let values = evaluate_equates(&analyzer, &proc.body.equates).unwrap();

        for ((name, expr, expected), (actual_name, actual_val)) in cases.iter().zip(values.iter()) {
            assert_eq!(actual_name, name);
            assert_eq!(
                actual_val,
                &EquateValue::Constant(ConstValue::Bool(*expected)),
                "unexpected result for `{expr}`"
            );
        }
    }
}
