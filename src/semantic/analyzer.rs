//! Validate symbols and types while transforming parser AST modules into semantic trees.
//! The analyzer also collects external routine prototypes and applies desugaring.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use crate::lex::{CluReal, SourceSpan};
use crate::parser::ast;

use super::builtins::{self, ResolvedOp};
use super::const_eval::Evaluator;
use super::const_eval::{self, Callee, ConstValue, EquateValue, RoutineName};
use super::desugar;
use super::error::SemanticError;
use super::instance::{Actual, ClusterType, Instance};
use super::library::{Abstraction, ClusterRoutine, Library, Sources};
use super::requirements::{Requirement, TypeSet};
use super::sem_tree::{
    Body, Cluster, Decl, ExceptionSpec, Expression, FieldInit, Fields, FormalId, HandlerArgs, Iter,
    IteratorTarget, LinkTarget, Module, OthersHandler, OwnVar, Parameter, Primary, Procedure,
    Prototype, Routine, RoutineBody, RoutineType, Statement, TagArm, TopLevelItem, TypeSpec,
    TypedExpression, WhenHandler,
};

/// A symbol bound in a lexical scope.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Binding {
    /// A formal parameter or local variable with its CLU type.
    Variable(TypeSpec),
    /// A name bound by an equate, which every use is replaced with.
    Constant {
        typ: TypeSpec,
        value: ConstValue,
    },
    /// A name an equate binds to a type (CLU §8.3.1), usable wherever a type spec is.
    Type(TypeSpec),
    TypeSet(Arc<TypeSet>),
    /// The current routine's own name (CLU §13), or the name of any routine of the cluster being
    /// analyzed (§13.3). Bound so nested scopes cannot redeclare it.
    Procedure,
    /// An equate left unevaluated during registration, possibly an unresolved name.
    Deferred(String),
}

impl From<EquateValue> for Binding {
    fn from(value: EquateValue) -> Self {
        match value {
            EquateValue::Constant(value) => Binding::Constant {
                typ: value.typ(),
                value,
            },
            EquateValue::Type(typ) => Binding::Type(typ),
            EquateValue::TypeSet(set) => Binding::TypeSet(set),
            EquateValue::Deferred(e) => Binding::Deferred(e),
        }
    }
}

#[derive(Debug)]
pub struct Analyzer<'lib> {
    module_name: String,
    pub(super) lib: &'lib Library,
    /// What the routine currently being analyzed produces, used to validate `return` and
    /// `yield`. It is only set in a routine's body.
    cur_outputs: Option<RoutineOutputs<'lib>>,
    /// Exceptions of the procedure currently being analyzed, sorted by name, used to validate
    /// `signal`.
    cur_signals: Option<&'lib [ExceptionSpec]>,
    scope_list: Vec<HashMap<String, Binding>>,
    /// Variables assigned on every path to the current statement. Active names are unique (§8.1).
    assigned: HashSet<String>,
    /// The cluster whose headings or routines are being analyzed, if any.
    cur_cluster: Option<CurrentCluster>,
    /// Which of the current routine's results and exception values its heading declares `cvt`.
    cur_cvt: CvtResults,
    /// Every routine the module names. Folding a constant drops the names in it, so equate
    /// evaluation records them through a shared borrow of the analyzer.
    invocations: RefCell<BTreeSet<Callee>>,
    /// How many loops enclose the statement being analyzed; `break` and `continue` need at least
    /// one.
    loop_depth: usize,
    /// Enclosing `except` statements whose attached statements are currently being analyzed,
    /// innermost last.
    handler_frames: Vec<HandlerFrame>,
    /// Library names the routine uses. CLU §8.1 forbids binding them locally, even in a
    /// disjoint scope. Lookups record references through a shared borrow of the analyzer.
    proc_external_refs: RefCell<HashSet<String>>,
    /// Names the current routine binds locally, in any of its scopes.
    proc_local_names: HashSet<String>,
    /// The clusters the module being analyzed defines. The module's other routines refer to them
    /// externally, as they do to clusters in the library.
    module_clusters: HashMap<String, bool>,
    /// During registration, even routines in later files are known by name.
    signature_sources: Option<Sources<'lib>>,
    /// The last unbound name in each deferred alias chain, by scoped equate key.
    pub(super) deferred_names: RefCell<HashMap<String, Arc<ast::Spanned<String>>>>,
    pub(super) needed_constants: HashSet<String>,
    pub(super) signature_scope: String,
    pub(super) next_type_set: Cell<usize>,
}

#[derive(Debug)]
struct HandlerFrame {
    handlers: Vec<HandlerEntry>,
    others: Option<Join>,
}

#[derive(Debug)]
struct HandlerEntry {
    names: Vec<String>,
    accepts_exit: bool,
    caught: Vec<(String, Vec<TypeSpec>)>,
    incoming: Join,
}

/// Intersect assignments from paths that reach the same point. None means no incoming path.
#[derive(Debug, Default)]
struct Join(Option<HashSet<String>>);

impl Join {
    fn include(&mut self, assigned: &HashSet<String>) {
        match &mut self.0 {
            Some(common) => common.retain(|name| assigned.contains(name)),
            None => self.0 = Some(assigned.clone()),
        }
    }

    fn fallthrough(&mut self, body: &Body, assigned: &HashSet<String>) {
        if !body.terminates() {
            self.include(assigned);
        }
    }
}

impl HandlerEntry {
    fn record_caught(&mut self, name: &str, types: &[TypeSpec]) {
        if !self
            .caught
            .iter()
            .any(|(caught_name, caught_types)| caught_name == name && caught_types == types)
        {
            self.caught.push((name.to_owned(), types.to_vec()));
        }
    }
}

#[derive(Default)]
pub(super) struct Signatures {
    pub routines: Vec<Signature>,
    pub generators: BTreeMap<String, Vec<Parameter>>,
    pub requirements: BTreeMap<String, Vec<Requirement>>,
}

impl<'lib> Analyzer<'lib> {
    /// Create a new analyzer for the named module, using the given library.
    pub fn new(name: &str, lib: &'lib Library) -> Self {
        Analyzer {
            module_name: name.to_owned(),
            lib,
            cur_outputs: None,
            cur_signals: None,
            scope_list: vec![HashMap::new()],
            assigned: HashSet::new(),
            cur_cluster: None,
            cur_cvt: CvtResults::default(),
            invocations: RefCell::default(),
            loop_depth: 0,
            handler_frames: Vec::new(),
            proc_external_refs: RefCell::new(HashSet::new()),
            proc_local_names: HashSet::new(),
            module_clusters: HashMap::new(),
            signature_sources: None,
            deferred_names: RefCell::default(),
            needed_constants: HashSet::new(),
            signature_scope: String::new(),
            next_type_set: Cell::new(0),
        }
    }

    /// Run analysis in a nested scope, removing it even when analysis fails.
    fn with_scope<T>(
        &mut self,
        analyze: impl FnOnce(&mut Self) -> Result<T, SemanticError>,
    ) -> Result<T, SemanticError> {
        self.scope_list.push(HashMap::new());
        let result = analyze(self);
        for name in self.scope_list.pop().unwrap().keys() {
            self.assigned.remove(name);
        }
        result
    }

    /// Push a handler frame while analyzing the statement an `except` or `resignal` attaches to,
    /// popping it even when analysis fails.
    fn with_handler_frame<T>(
        &mut self,
        entries: impl IntoIterator<Item = (Vec<String>, bool)>,
        has_others: bool,
        analyze: impl FnOnce(&mut Self) -> Result<T, SemanticError>,
    ) -> Result<(T, HandlerFrame), SemanticError> {
        let frame = HandlerFrame {
            handlers: entries
                .into_iter()
                .map(|(names, accepts_exit)| HandlerEntry {
                    names,
                    accepts_exit,
                    caught: Vec::new(),
                    incoming: Join::default(),
                })
                .collect(),
            others: has_others.then(Join::default),
        };
        self.handler_frames.push(frame);
        let result = analyze(self);
        let frame = self
            .handler_frames
            .pop()
            .expect("handler frame stack is balanced");
        Ok((result?, frame))
    }

    /// Find the closest `when` entry for `name`, stopping if an enclosing `others` catches it
    /// first.
    fn find_handler(&mut self, name: &str) -> Option<&mut HandlerEntry> {
        for frame in self.handler_frames.iter_mut().rev() {
            if let Some(entry) = frame
                .handlers
                .iter_mut()
                .find(|entry| entry.names.iter().any(|n| n == name))
            {
                entry.incoming.include(&self.assigned);
                return Some(entry);
            }
            if let Some(others) = &mut frame.others {
                others.include(&self.assigned);
                return None;
            }
        }
        None
    }

    /// Record an exception raised inside the innermost statement with a matching handler.
    fn raise(&mut self, name: &str, types: &[TypeSpec]) {
        if let Some(entry) = self.find_handler(name) {
            entry.record_caught(name, types);
        }
    }

    /// Validate an `exit` against its closest enclosing handler and record the carried types on it
    /// (§12.4).
    fn exit_target(&mut self, name: &str, types: &[TypeSpec]) -> Result<(), SemanticError> {
        let Some(entry) = self.find_handler(name).filter(|entry| entry.accepts_exit) else {
            return Err(SemanticError::ExitNotHandled(name.to_owned()));
        };
        if name == "failure" && types != [TypeSpec::String] {
            return Err(SemanticError::TypeMismatch(
                format_type_list(types),
                TypeSpec::String.to_string(),
            ));
        }
        entry.record_caught(name, types);
        Ok(())
    }

    fn raise_failure(&mut self) {
        self.raise("failure", &[TypeSpec::String]);
    }

    fn raise_op(&mut self, op: &ResolvedOp) {
        self.raise_failure();
        for (name, types) in op.signals() {
            self.raise(name, types);
        }
    }

    /// Get a mutable reference to the current scope.
    fn cur_scope(&mut self) -> &mut HashMap<String, Binding> {
        self.scope_list
            .last_mut()
            .expect("scope stack is never empty")
    }

    /// Insert or overwrite a variable binding in the current scope without duplicate checks.
    /// Used by `bind_variable` and to replace heading placeholders.
    fn insert_variable_binding(&mut self, name: String, typ: TypeSpec) {
        self.cur_scope().insert(name, Binding::Variable(typ));
    }

    /// Returns `true` if `name` is bound in any active lexical scope (ignoring file equates).
    pub(super) fn in_scope(&self, name: &str) -> bool {
        self.scope_list.iter().any(|scope| scope.contains_key(name))
    }

    /// Reject `name` if it is already bound in an active lexical scope (does not check file
    /// equates or record external references).
    fn ensure_no_lexical_binding(&self, name: &str) -> Result<(), SemanticError> {
        if self.in_scope(name) {
            return Err(SemanticError::DuplicateSymbol(name.to_owned()));
        }
        Ok(())
    }

    /// Find the binding for a name, closest scope first, then in the library.
    ///
    /// A library binding records `name` in `proc_external_refs` so CLU §8.1 can reject any local
    /// binding of the same name elsewhere in the routine.
    pub(super) fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scope_list
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .or_else(|| {
                let binding = self.lib.equate(name)?;
                self.proc_external_refs.borrow_mut().insert(name.to_owned());
                Some(binding)
            })
    }

    /// Get the type of a variable that an assignment stores to.
    fn resolve_assignable_var(&self, name: &str) -> Result<TypeSpec, SemanticError> {
        match self.lookup(name) {
            Some(Binding::Variable(typ)) => Ok(typ.clone()),
            Some(Binding::Constant { .. } | Binding::Type(_) | Binding::TypeSet(_)) => {
                Err(SemanticError::AssignToConstant(name.to_owned()))
            }
            Some(Binding::Procedure) | None => Err(SemanticError::UndefinedSymbol(name.to_owned())),
            Some(Binding::Deferred(e)) => Err(SemanticError::SignatureConstant(e.clone())),
        }
    }

    /// Record a name that the current routine binds, rejecting one that it already refers to
    /// externally (either an external procedure call or a file equate).
    fn declare_local(&mut self, name: &str) -> Result<(), SemanticError> {
        if self.proc_external_refs.borrow().contains(name) {
            return Err(SemanticError::DuplicateSymbol(name.to_owned()));
        }
        self.proc_local_names.insert(name.to_owned());
        Ok(())
    }

    /// Bind a new local variable in the current scope, rejecting duplicates and external-ref
    /// conflicts.
    fn bind_variable(&mut self, name: &str, typ: TypeSpec) -> Result<(), SemanticError> {
        self.ensure_no_lexical_binding(name)?;
        self.declare_local(name)?;
        self.insert_variable_binding(name.to_owned(), typ);
        Ok(())
    }

    /// Evaluate an equate group and bind its names in the current scope.
    fn process_equates(&mut self, equates: &[ast::SpannedEquate]) -> Result<(), SemanticError> {
        self.check_equates_not_external(equates)?;
        let values = const_eval::evaluate_equates(self, equates)?;
        self.bind_local_equates(values);
        Ok(())
    }

    /// Evaluate a cluster's equates and rep, bind the equates in the current scope, and return
    /// the rep.
    fn process_cluster_equates(
        &mut self,
        cluster: &ast::Cluster,
    ) -> Result<TypeSpec, SemanticError> {
        self.check_equates_not_external(&cluster.equates)?;
        let (rep, values) = const_eval::evaluate_cluster_equates(
            self,
            &cluster.name,
            &cluster.rep,
            &cluster.equates,
        )?;
        self.bind_local_equates(values);
        Ok(rep)
    }

    fn check_equates_not_external(
        &self,
        equates: &[ast::SpannedEquate],
    ) -> Result<(), SemanticError> {
        for equate in equates {
            if self.proc_external_refs.borrow().contains(&equate.node.name) {
                return Err(
                    SemanticError::DuplicateSymbol(equate.node.name.clone()).at(equate.span)
                );
            }
        }
        Ok(())
    }

    fn bind_local_equates(&mut self, values: Vec<(String, EquateValue)>) {
        for (name, value) in values {
            self.proc_local_names.insert(name.clone());
            self.bind_equate(name, value);
        }
    }

    fn bind_equate(&mut self, name: String, value: EquateValue) {
        self.cur_scope().insert(name, value.into());
    }

    /// Evaluate an equate file's equates against the equates already in `lib`.
    pub(super) fn resolve_equates(
        equates: &[ast::SpannedEquate],
        lib: &Library,
    ) -> Result<Vec<(String, Binding)>, SemanticError> {
        let analyzer = Analyzer::new("", lib);
        let values = const_eval::evaluate_equates(&analyzer, equates)?;
        Ok(values
            .into_iter()
            .map(|(name, value)| (name, value.into()))
            .collect())
    }

    /// Resolve the types in each routine's signature, in source order, in the routine's own
    /// scope. Signatures are resolved once, here, so that a caller in another module never
    /// resolves them against its own equates. A cluster contributes the signature of each of its
    /// routines, in source order.
    ///
    /// Start with type equates alone. If an actual needs a constant, include it and its
    /// dependencies on the next pass. Unused routine values can refer to later modules.
    pub(super) fn resolve_signatures(
        ast: &ast::Module,
        lib: &Library,
        sources: Option<Sources<'lib>>,
    ) -> Result<Signatures, SemanticError> {
        let mut needed = HashSet::new();
        loop {
            let mut analyzer = Analyzer::new("", lib);
            analyzer.signature_sources = sources;
            analyzer.needed_constants = needed;
            let result = analyzer.signatures(ast);
            needed = analyzer.needed_constants;
            if let Err(e) = &result {
                if let SemanticError::SignatureConstant(name) = e.cause() {
                    if needed.insert(name.clone()) {
                        continue;
                    }
                }
            }
            return result;
        }
    }

    fn signatures(&mut self, ast: &ast::Module) -> Result<Signatures, SemanticError> {
        self.process_module_scope(ast)?;
        let mut signatures = Signatures::default();
        for (index, item) in ast.components.iter().enumerate() {
            self.bind_module_equates(ast, index)?;
            match &item.node {
                ast::TopLevelItem::Procedure(procedure) => {
                    self.resolve_signature(procedure.into(), &mut signatures)
                        .map_err(|error| error.at(item.span))?;
                }
                ast::TopLevelItem::Iterator(iterator) => {
                    self.resolve_signature(iterator.into(), &mut signatures)
                        .map_err(|error| error.at(item.span))?;
                }
                ast::TopLevelItem::Cluster(cluster) => {
                    check_cluster_heading(cluster).map_err(|error| error.at(item.span))?;
                    self.in_cluster(cluster, |analyzer, parameters| {
                        let requirements =
                            analyzer.resolve_requirements(&cluster.restrictions, &[])?;
                        if !requirements.is_empty() {
                            signatures
                                .requirements
                                .insert(cluster.name.clone(), requirements);
                        }
                        if !parameters.is_empty() {
                            signatures
                                .generators
                                .insert(cluster.name.clone(), parameters);
                        }
                        for routine in &cluster.routines {
                            analyzer
                                .resolve_signature((&routine.node).into(), &mut signatures)
                                .map_err(|error| error.at(routine.span))?;
                        }
                        Ok(())
                    })
                    .map_err(|error| error.at(item.span))?;
                }
            }
        }
        Ok(signatures)
    }

    fn resolve_signature(
        &mut self,
        routine: RoutineSyntax<'_>,
        signatures: &mut Signatures,
    ) -> Result<(), SemanticError> {
        let mut resolve = |analyzer: &mut Self| {
            analyzer.in_routine_scope(routine, |analyzer, heading, parameters| {
                let inherited = analyzer
                    .cur_cluster_name()
                    .and_then(|c| signatures.requirements.get(c))
                    .map_or(&[][..], Vec::as_slice);
                let requirements =
                    analyzer.resolve_requirements(routine.restrictions, inherited)?;
                if !requirements.is_empty() {
                    signatures
                        .requirements
                        .insert(analyzer.routine_name(routine.name), requirements);
                }
                if !parameters.is_empty() {
                    signatures
                        .generators
                        .insert(analyzer.routine_name(routine.name), parameters);
                }
                signatures.routines.push(heading.signature());
                Ok(())
            })
        };
        if self.cur_cluster.is_some() {
            resolve(self)
        } else {
            self.in_module_unit(resolve)
        }
    }

    fn routine_name(&self, name: &str) -> String {
        match self.cur_cluster_name() {
            Some(cluster) => format!("{cluster}${name}"),
            None => name.to_owned(),
        }
    }

    fn bind_parameters(
        &mut self,
        owner: &str,
        parameters: &[ast::Parameter],
    ) -> Result<(), SemanticError> {
        self.signature_scope = owner.to_owned();
        let mut registered = self.lib.parameters(owner).unwrap_or_default().iter();
        for group in parameters {
            for name in &group.names {
                self.ensure_no_lexical_binding(&name.node)
                    .and_then(|()| self.declare_local(&name.node))
                    .map_err(|e| e.at(name.span))?;
                let binding = match (&group.kind, registered.next()) {
                    (ast::ParameterKind::Type, None) if self.defers_constants() => {
                        Binding::Type(TypeSpec::Parameter(Arc::new(FormalId {
                            owner: owner.to_owned(),
                            name: name.node.clone(),
                        })))
                    }
                    (ast::ParameterKind::Constant(_), None) if self.defers_constants() => {
                        let id = Arc::new(FormalId {
                            owner: owner.into(),
                            name: name.node.clone(),
                        });
                        let typ = TypeSpec::Parameter(id.clone());
                        Binding::Constant {
                            typ: typ.clone(),
                            value: ConstValue::Parameter(id, typ),
                        }
                    }
                    (ast::ParameterKind::Type, Some(Parameter::Type(id)))
                        if id.name == name.node =>
                    {
                        Binding::Type(TypeSpec::Parameter(id.clone()))
                    }
                    (ast::ParameterKind::Constant(_), Some(Parameter::Constant(id, typ)))
                        if id.name == name.node =>
                    {
                        Binding::Constant {
                            typ: typ.clone(),
                            value: ConstValue::Parameter(id.clone(), typ.clone()),
                        }
                    }
                    _ => return Err(SemanticError::InvalidState),
                };
                self.cur_scope().insert(name.node.clone(), binding);
            }
        }
        Ok(())
    }

    // Resolve after the heading's equates, since even a parameter type may name a local alias.
    fn resolve_parameters(
        &self,
        owner: &str,
        parameters: &[ast::Parameter],
    ) -> Result<Vec<Parameter>, SemanticError> {
        let mut resolved = vec![];
        for group in parameters {
            let kind = match &group.kind {
                ast::ParameterKind::Type => None,
                ast::ParameterKind::Constant(typ) => {
                    let span = group.names.first().and_then(|name| name.span);
                    let typ = self.process_typespec(typ).map_err(|e| e.at(span))?;
                    if !matches!(
                        typ,
                        TypeSpec::Int
                            | TypeSpec::Real
                            | TypeSpec::Bool
                            | TypeSpec::Char
                            | TypeSpec::String
                            | TypeSpec::Null
                    ) {
                        return Err(SemanticError::InvalidParameterType(typ.to_string()).at(span));
                    }
                    Some(typ)
                }
            };
            for name in &group.names {
                let id = Arc::new(FormalId {
                    owner: owner.to_owned(),
                    name: name.node.clone(),
                });
                resolved.push(match &kind {
                    Some(typ) => Parameter::Constant(id, typ.clone()),
                    None => Parameter::Type(id),
                });
            }
        }
        Ok(resolved)
    }

    /// Analyze a parsed module, performing type checking and producing a semantic tree.
    pub fn analyze(&mut self, ast: &ast::Module) -> Result<Module, SemanticError> {
        let module = self.process_module(ast);
        self.invocations.get_mut().clear();
        // Module equates can record file equates outside any routine.
        self.proc_external_refs.get_mut().clear();
        Ok(desugar::desugar_module(module?))
    }

    /// Note a module's clusters, and check in source order that no two equates or definitions
    /// share a name, reporting the second of the two.
    fn process_module_scope(&mut self, ast: &ast::Module) -> Result<(), SemanticError> {
        self.module_clusters = ast
            .components
            .iter()
            .filter_map(|item| match &item.node {
                ast::TopLevelItem::Cluster(c) => Some((c.name.clone(), !c.parameters.is_empty())),
                ast::TopLevelItem::Procedure(_) | ast::TopLevelItem::Iterator(_) => None,
            })
            .collect();
        let mut equates = HashSet::new();
        let mut definitions = HashSet::new();
        let mut groups = ast.equates.iter().peekable();
        for (index, item) in ast.components.iter().enumerate() {
            while let Some(group) = groups.next_if(|g| g.before == index) {
                for equate in &group.equates {
                    let name = equate.node.name.as_str();
                    if definitions.contains(name) || !equates.insert(name) {
                        return Err(SemanticError::DuplicateSymbol(name.to_owned()).at(equate.span));
                    }
                }
            }
            let name = item.node.name();
            if !definitions.insert(name) || equates.contains(name) {
                return Err(SemanticError::DuplicateSymbol(name.to_owned()).at(item.span));
            }
        }
        Ok(())
    }

    /// Bind the equates that come just before definition `index`. Module equates stay in effect
    /// to the end of the file, so the definitions after them can use them too.
    ///
    /// As in pclu, a group's external names are forgotten when the group ends, so a later group
    /// or routine may bind a name that an earlier group used externally. Each equate is resolved
    /// where it appears, so the earlier one keeps its external meaning.
    fn bind_module_equates(
        &mut self,
        ast: &ast::Module,
        index: usize,
    ) -> Result<(), SemanticError> {
        let outer_external_refs = std::mem::take(self.proc_external_refs.get_mut());
        let result = ast
            .equates
            .iter()
            .filter(|g| g.before == index)
            .try_for_each(|group| {
                // Module equates live outside any routine, so they don't populate
                // `proc_local_names`.
                for (name, value) in const_eval::evaluate_equates(self, &group.equates)? {
                    self.bind_equate(name, value);
                }
                Ok(())
            });
        *self.proc_external_refs.get_mut() = outer_external_refs;
        result
    }

    /// Process a module's components, collecting prototypes for external routines.
    fn process_module(&mut self, ast: &ast::Module) -> Result<Module, SemanticError> {
        self.with_scope(|analyzer| {
            analyzer.process_module_scope(ast)?;
            let mut tli_list = vec![];
            for (index, item) in ast.components.iter().enumerate() {
                analyzer.bind_module_equates(ast, index)?;
                match &item.node {
                    ast::TopLevelItem::Procedure(p) => {
                        let procedure = analyzer
                            .process_procedure(p)
                            .map_err(|error| error.at(item.span))?;
                        tli_list.push(TopLevelItem::Procedure(procedure));
                    }
                    ast::TopLevelItem::Iterator(it) => {
                        let iterator = analyzer
                            .process_iterator(it)
                            .map_err(|error| error.at(item.span))?;
                        tli_list.push(TopLevelItem::Iterator(iterator));
                    }
                    ast::TopLevelItem::Cluster(c) => {
                        let cluster = analyzer
                            .process_cluster(c)
                            .map_err(|error| error.at(item.span))?;
                        tli_list.push(TopLevelItem::Cluster(cluster));
                    }
                }
            }
            let extern_protos = analyzer.process_external_prototypes()?;
            Ok(Module {
                components: tli_list,
                external_prototypes: extern_protos,
            })
        })
    }

    fn process_procedure(&mut self, p: &ast::Procedure) -> Result<Procedure, SemanticError> {
        let Some(Abstraction::Proc {
            returns, signals, ..
        }) = self.lib.definition(&p.name, LinkTarget::Compiled)
        else {
            return Err(SemanticError::UndefinedSymbol(p.name.clone()));
        };
        self.in_module_unit(|analyzer| {
            match analyzer.process_routine(
                p.into(),
                p.name.clone(),
                RoutineOutputs::Returns(returns),
                signals,
            )? {
                Routine::Procedure(procedure) => Ok(procedure),
                Routine::Iterator(_) => Err(SemanticError::InvalidState),
            }
        })
    }

    fn process_iterator(&mut self, it: &ast::Iter) -> Result<Iter, SemanticError> {
        let Some(Abstraction::Iter {
            yields, signals, ..
        }) = self.lib.definition(&it.name, LinkTarget::Compiled)
        else {
            return Err(SemanticError::UndefinedSymbol(it.name.clone()));
        };
        self.in_module_unit(|analyzer| {
            match analyzer.process_routine(
                it.into(),
                it.name.clone(),
                RoutineOutputs::Yields(yields),
                signals,
            )? {
                Routine::Iterator(iterator) => Ok(iterator),
                Routine::Procedure(_) => Err(SemanticError::InvalidState),
            }
        })
    }

    /// Analyze a cluster's own variables, then each of its routines, named `cluster$routine`.
    /// The routines can call each other's procedures by their bare names (CLU §13.3), the own
    /// variables are visible to every routine (§13.5), and the whole cluster is one module for the
    /// rule that a name is either local or external (§8.1).
    fn process_cluster(&mut self, cluster: &ast::Cluster) -> Result<Cluster, SemanticError> {
        let Some(routines) = self.lib.cluster(&cluster.name) else {
            return Err(SemanticError::UndefinedSymbol(cluster.name.clone()));
        };
        let (own_vars, routines) = self.in_cluster(cluster, |analyzer, _| {
            analyzer.resolve_requirements(&cluster.restrictions, &[])?;
            let own_vars = analyzer.process_own_vars(&cluster.own_vars)?;
            let routines = cluster
                .routines
                .iter()
                .map(|routine| {
                    let syntax: RoutineSyntax<'_> = (&routine.node).into();
                    let name = syntax.name;
                    let signature = &routines
                        .get(name)
                        .ok_or(SemanticError::InvalidState)?
                        .signature;
                    let outputs = match (syntax.iterator, &signature.outputs) {
                        (false, Outputs::Returns(returns)) => RoutineOutputs::Returns(returns),
                        (true, Outputs::Yields(yields)) => RoutineOutputs::Yields(yields),
                        _ => return Err(SemanticError::InvalidState.at(routine.span)),
                    };
                    analyzer
                        .process_routine(
                            syntax,
                            format!("{}${name}", cluster.name),
                            outputs,
                            &signature.signals,
                        )
                        .map_err(|error| error.at(routine.span))
                })
                .collect::<Result<_, _>>()?;
            Ok((own_vars, routines))
        })?;
        Ok(Cluster {
            name: cluster.name.clone(),
            operations: cluster
                .operations
                .iter()
                .map(|op| format!("{}${}", cluster.name, op.node))
                .collect(),
            own_vars,
            routines,
        })
    }

    /// Analyze routine `ast` into a procedure or iterator called `name`, whose resolved results
    /// and signals are `returns` and `signals`.
    fn process_routine(
        &mut self,
        ast: RoutineSyntax<'_>,
        name: String,
        outputs: RoutineOutputs<'lib>,
        signals: &'lib [ExceptionSpec],
    ) -> Result<Routine, SemanticError> {
        let outer = std::mem::take(&mut self.assigned);
        let prev_outputs = self.cur_outputs.replace(outputs);
        let prev_signals = self.cur_signals.replace(signals);
        let result = self.in_routine_scope(ast, |analyzer, heading, routine_parameters| {
            analyzer.resolve_requirements(ast.restrictions, &[])?;
            let prev_cvt = std::mem::replace(&mut analyzer.cur_cvt, heading.cvt);
            let body = analyzer.process_routine_body(ast.body);
            analyzer.cur_cvt = prev_cvt;
            let body = body?;
            let parameters = analyzer
                .cur_cluster_name()
                .and_then(|c| analyzer.lib.parameters(c))
                .unwrap_or_default()
                .iter()
                .cloned()
                .chain(routine_parameters)
                .collect();
            let parameters = super::requirements::Parameters {
                formals: parameters,
                required: analyzer.requirements(&name).cloned().collect(),
            };
            Ok(match heading.outputs {
                Outputs::Returns(returns) => Routine::Procedure(Procedure {
                    name,
                    parameters,
                    arg_list: heading.args,
                    returns,
                    signals: signals.to_vec(),
                    body,
                }),
                Outputs::Yields(yields) => Routine::Iterator(Iter {
                    name,
                    parameters,
                    arg_list: heading.args,
                    yields,
                    signals: signals.to_vec(),
                    body,
                }),
            })
        });
        self.assigned = outer;
        self.cur_outputs = prev_outputs;
        self.cur_signals = prev_signals;
        result
    }

    fn process_external_prototypes(&self) -> Result<Vec<Prototype>, SemanticError> {
        let mut protos = vec![];
        for callee in self.invocations.borrow().iter() {
            let module = self.lib.get_definition_module(&callee.abstraction);
            if callee.target == LinkTarget::Compiled && module == Some(self.module_name.as_str()) {
                continue;
            }
            let undefined = || SemanticError::UndefinedSymbol(callee.abstraction.clone());
            let prototype = match &callee.operation {
                None => {
                    let name = &callee.abstraction;
                    let definition = self.lib.definition(name, callee.target);
                    let (args, outputs, signals) = match definition {
                        Some(Abstraction::Proc {
                            args,
                            returns,
                            signals,
                            ..
                        }) => (args, Outputs::Returns(returns.clone()), signals),
                        Some(Abstraction::Iter {
                            args,
                            yields,
                            signals,
                            ..
                        }) => (args, Outputs::Yields(yields.clone()), signals),
                        _ => return Err(undefined()),
                    };
                    Prototype {
                        target: callee.target,
                        name: callee.key(),
                        args: args.clone(),
                        outputs,
                        signals: signals.clone(),
                    }
                }
                Some(operation) => {
                    let routine = self
                        .lib
                        .cluster(&callee.abstraction)
                        .and_then(|routines| routines.get(operation))
                        .ok_or_else(undefined)?;
                    let signature = routine.signature.clone();
                    Prototype {
                        target: LinkTarget::Compiled,
                        name: callee.key(),
                        args: signature.args,
                        outputs: signature.outputs,
                        signals: signature.signals,
                    }
                }
            };
            protos.push(prototype);
        }
        Ok(protos)
    }

    /// Run `analyze` in the scope of cluster `cluster`, as one module. The cluster's name and the
    /// names of its routines are local to the cluster, throughout its body, and so is `rep`
    /// (CLU §13, §13.3).
    fn in_cluster<T>(
        &mut self,
        cluster: &ast::Cluster,
        analyze: impl FnOnce(&mut Self, Vec<Parameter>) -> Result<T, SemanticError>,
    ) -> Result<T, SemanticError> {
        self.in_module_unit(|analyzer| {
            analyzer.with_scope(|analyzer| {
                let name = Arc::new(cluster.name.clone());
                analyzer.cur_scope().insert(
                    cluster.name.clone(),
                    Binding::Type(TypeSpec::Cluster(Arc::new(cluster.name.clone().into()))),
                );
                for routine in &cluster.routines {
                    let name = routine.node.name();
                    analyzer
                        .ensure_no_lexical_binding(name)
                        .and_then(|()| analyzer.declare_local(name))
                        .map_err(|error| error.at(routine.span))?;
                    analyzer
                        .cur_scope()
                        .insert(name.to_owned(), Binding::Procedure);
                }
                analyzer.bind_parameters(&cluster.name, &cluster.parameters)?;
                let rep = analyzer.process_cluster_equates(cluster)?;
                let parameters = analyzer.resolve_parameters(&cluster.name, &cluster.parameters)?;
                let typ = Arc::new(ClusterType {
                    name: cluster.name.clone(),
                    actuals: parameters.iter().map(Parameter::symbolic).collect(),
                });
                let outer = analyzer
                    .cur_cluster
                    .replace(CurrentCluster { name, typ, rep });
                let result = analyze(analyzer, parameters);
                analyzer.cur_cluster = outer;
                result
            })
        })
    }

    /// Run `analyze` as one CLU module: a procedure, or a whole cluster. A name the module refers
    /// to externally can't also be a local name anywhere in the module (CLU §8.1).
    fn in_module_unit<T>(
        &mut self,
        analyze: impl FnOnce(&mut Self) -> Result<T, SemanticError>,
    ) -> Result<T, SemanticError> {
        let outer_scope = std::mem::take(&mut self.signature_scope);
        let outer_external_refs = std::mem::take(self.proc_external_refs.get_mut());
        let outer_local_names = std::mem::take(&mut self.proc_local_names);
        let result = analyze(self);
        let result = result.and_then(|value| self.check_external_refs().map(|()| value));
        *self.proc_external_refs.get_mut() = outer_external_refs;
        self.signature_scope = outer_scope;
        self.proc_local_names = outer_local_names;
        result
    }

    /// Run `analyze` in the scope of routine `ast`, with its heading resolved. The routine's name
    /// is bound in a scope of its own, and the heading and routine body form one scoping unit
    /// (CLU §8.1), so the body's equates can name the heading's types.
    fn in_routine_scope<T>(
        &mut self,
        ast: RoutineSyntax<'_>,
        analyze: impl FnOnce(&mut Self, Heading, Vec<Parameter>) -> Result<T, SemanticError>,
    ) -> Result<T, SemanticError> {
        let outer_scope = std::mem::take(&mut self.signature_scope);
        let result = self.with_scope(|analyzer| {
            analyzer
                .cur_scope()
                .insert(ast.name.to_owned(), Binding::Procedure);
            analyzer.with_scope(|analyzer| {
                let heading = analyzer.process_heading(ast)?;
                let parameters = analyzer
                    .resolve_parameters(&analyzer.routine_name(ast.name), ast.parameters)?;
                analyze(analyzer, heading, parameters)
            })
        });
        self.signature_scope = outer_scope;
        result
    }

    /// Reject a name the routine both binds locally and refers to externally. Most conflicts are
    /// reported where the second use happens, but a local that goes out of scope before a file
    /// equate of the same name is used is only caught here.
    fn check_external_refs(&self) -> Result<(), SemanticError> {
        let external_refs = self.proc_external_refs.borrow();
        match self
            .proc_local_names
            .iter()
            .filter(|name| external_refs.contains(*name))
            .min()
        {
            Some(name) => Err(SemanticError::DuplicateSymbol(name.clone())),
            None => Ok(()),
        }
    }

    /// Heading types can use body equates, but equates cannot use the variables
    /// in the heading. Bind placeholders until the equates have been evaluated.
    fn process_heading_equates(
        &mut self,
        decls: &[ast::Decl],
        equates: &[ast::SpannedEquate],
    ) -> Result<(), SemanticError> {
        for decl in decls {
            for name in &decl.names {
                self.bind_variable(name, TypeSpec::Null)?;
            }
        }
        self.process_equates(equates)
    }

    /// Bind a routine's formals and routine-body equates, and resolve its heading's types.
    fn process_heading(&mut self, ast: RoutineSyntax<'_>) -> Result<Heading, SemanticError> {
        self.bind_parameters(&self.routine_name(ast.name), ast.parameters)?;
        self.process_heading_equates(ast.arg_list, &ast.body.equates)?;
        let mut args = Vec::with_capacity(ast.arg_list.len());
        for decl in ast.arg_list {
            let (typ, abstract_typ) = self.heading_type(&decl.typ)?;
            for name in &decl.names {
                self.insert_variable_binding(name.clone(), typ.clone());
                self.assigned.insert(name.clone());
            }
            args.push(Decl {
                names: decl.names.clone(),
                typ,
                abstract_typ,
            });
        }
        let mut cvt = CvtResults::default();
        let mut output_types = Vec::with_capacity(ast.outputs.len());
        for typ in ast.outputs {
            let (typ, abstract_typ) = self.heading_type(typ)?;
            cvt.outputs.push(abstract_typ.is_some());
            output_types.push(abstract_typ.unwrap_or(typ));
        }
        let outputs = if ast.iterator {
            Outputs::Yields(output_types)
        } else {
            Outputs::Returns(output_types)
        };
        let mut names = HashSet::new();
        let mut signals = Vec::with_capacity(ast.signals.len());
        for exception in ast.signals {
            super::sem_tree::check_signal_name(&mut names, &exception.name)?;
            let mut types = Vec::with_capacity(exception.types.len());
            let mut cvt_values = Vec::with_capacity(exception.types.len());
            for typ in &exception.types {
                let (typ, abstract_typ) = self.heading_type(typ)?;
                cvt_values.push(abstract_typ.is_some());
                types.push(abstract_typ.unwrap_or(typ));
            }
            cvt.signals.insert(exception.name.clone(), cvt_values);
            signals.push(ExceptionSpec {
                name: exception.name.clone(),
                types,
            });
        }
        Ok(Heading {
            args,
            outputs,
            signals,
            cvt,
        })
    }

    /// Resolve a type in a routine's heading. In a cluster, a whole `cvt` type is the cluster's
    /// rep to the routine's body, and the cluster's type, returned second, to its callers
    /// (CLU §13.3).
    fn heading_type(
        &self,
        ast: &ast::TypeSpec,
    ) -> Result<(TypeSpec, Option<TypeSpec>), SemanticError> {
        match (ast, &self.cur_cluster) {
            (ast::TypeSpec::Cvt, Some(cluster)) => Ok((
                cluster.rep.clone(),
                Some(TypeSpec::Cluster(cluster.typ.clone())),
            )),
            _ => Ok((self.process_typespec(ast)?, None)),
        }
    }

    /// Analyze a routine body's own variables and statements in the heading's scope (CLU §8.1).
    /// Its equates are already bound by `process_heading`.
    fn process_routine_body(
        &mut self,
        ast: &ast::RoutineBody,
    ) -> Result<RoutineBody, SemanticError> {
        // A recursive or later call can skip incomplete own initializers (§13.5).
        let formals = self.assigned.clone();
        let own_vars = self.process_own_vars(&ast.own_vars)?;
        self.assigned = formals;
        let statements = self.process_statements(&ast.statements)?;
        Ok(RoutineBody {
            own_vars,
            statements,
        })
    }

    fn process_own_vars(
        &mut self,
        own_vars: &[ast::SpannedStatement],
    ) -> Result<Vec<OwnVar>, SemanticError> {
        own_vars
            .iter()
            .map(|own_var| {
                self.process_own_var(&own_var.node)
                    .map_err(|error| error.at(own_var.span))
            })
            .collect()
    }

    /// Check an own variable's declaration as the statement it would be without `own`, then
    /// split it into the variables and the assignment that initializes them.
    fn process_own_var(&mut self, ast: &ast::Statement) -> Result<OwnVar, SemanticError> {
        Ok(match self.process_statement(ast)? {
            Statement::Decl { vars, typ } => OwnVar {
                vars: vars.into_iter().map(|name| (name, typ.clone())).collect(),
                init: None,
            },
            Statement::InitializeVariable { name, typ, exp } => OwnVar {
                vars: vec![(name.clone(), typ)],
                init: Some(Statement::Assign { name, exp }),
            },
            Statement::DeclInit { vars, assign } => OwnVar {
                vars,
                init: Some(*assign),
            },
            _ => return Err(SemanticError::InvalidState),
        })
    }

    fn process_statement(&mut self, ast: &ast::Statement) -> Result<Statement, SemanticError> {
        let statement = match ast {
            ast::Statement::Return(exprs) => self.process_return(exprs),
            ast::Statement::Yield(exprs) => self.process_yield(exprs),
            ast::Statement::Signal { name, values } => self.process_signal(name, values),
            ast::Statement::Exit { name, values } => self.process_exit(name, values),
            ast::Statement::Except {
                statement,
                handlers,
                others,
            } => self.process_except(statement, handlers, others.as_ref()),
            ast::Statement::Resignal { statement, names } => {
                self.process_resignal(statement, names)
            }
            ast::Statement::InitializeVariable { name, typ, exp } => {
                self.process_initialize_variable(name, typ, exp)
            }
            ast::Statement::Decl { vars, typ } => self.process_decl(vars, typ),
            ast::Statement::Assign { name, exp } => self.process_assign(name, exp),
            ast::Statement::ElementUpdate {
                target,
                index,
                value,
            } => self.process_element_update(target, index, value),
            ast::Statement::FieldUpdate {
                target,
                name,
                value,
            } => self.process_field_update(target, name, value),
            ast::Statement::MultiAssign { names, exps } => self.process_multi_assign(names, exps),
            ast::Statement::MultiAssignInvocation {
                names,
                target,
                args,
            } => self.process_multi_assign_invocation(names, target, args),
            ast::Statement::DeclInitInvocation {
                decls,
                target,
                args,
            } => self.process_decl_init_invocation(decls, target, args),
            ast::Statement::If {
                condition,
                then,
                else_,
            } => self.process_if(condition, then, else_.as_ref()),
            ast::Statement::For {
                bindings,
                call,
                body,
            } => self.process_for(bindings, call, body),
            ast::Statement::While { condition, body } => self.process_while(condition, body),
            ast::Statement::TagCase {
                subject,
                arms,
                others,
            } => self.process_tagcase(subject, arms, others.as_ref()),
            ast::Statement::Break if self.loop_depth > 0 => Ok(Statement::Break),
            ast::Statement::Continue if self.loop_depth > 0 => Ok(Statement::Continue),
            ast::Statement::Break => Err(SemanticError::OutsideLoop("break".to_owned())),
            ast::Statement::Continue => Err(SemanticError::OutsideLoop("continue".to_owned())),
            ast::Statement::Block(body) => Ok(Statement::Block(self.process_body(body)?)),
            ast::Statement::Invocation { target, args } => {
                self.process_invocation_statement(target, args)
            }
        }?;
        // A failing right-hand side reaches its handler before any target is written.
        match &statement {
            Statement::InitializeVariable { name, .. } | Statement::Assign { name, .. } => {
                self.assigned.insert(name.clone());
            }
            Statement::DeclInit { vars, .. } => {
                self.assigned.extend(vars.iter().map(|(n, _)| n.clone()))
            }
            Statement::MultiAssign { names, .. }
            | Statement::MultiAssignInvocation { names, .. }
            | Statement::MultiAssignBuiltinCall { names, .. } => {
                self.assigned.extend(names.iter().cloned())
            }
            _ => {}
        }
        Ok(statement)
    }

    /// `return` passes back the procedure's results. An iterator's `return` just finishes it, so
    /// it takes no values (CLU §11.7).
    fn process_return(
        &mut self,
        exprs: &[ast::SpannedExpression],
    ) -> Result<Statement, SemanticError> {
        let returns = match self.cur_outputs {
            Some(RoutineOutputs::Returns(returns)) => returns,
            Some(RoutineOutputs::Yields(_)) => &[],
            None => return Err(SemanticError::InvalidState),
        };
        if exprs.len() != returns.len() {
            return Err(SemanticError::ReturnCountMismatch {
                expected: returns.len(),
                got: exprs.len(),
            });
        }
        let cvt = self.cur_cvt.outputs.clone();
        Ok(Statement::Return(
            self.process_results(exprs, returns, &cvt)?,
        ))
    }

    /// `yield` passes one item to the `for` statement, so it only appears in an iterator (CLU
    /// §11.8).
    fn process_yield(
        &mut self,
        exprs: &[ast::SpannedExpression],
    ) -> Result<Statement, SemanticError> {
        let yields = match self.cur_outputs {
            Some(RoutineOutputs::Yields(yields)) => yields,
            Some(RoutineOutputs::Returns(_)) => return Err(SemanticError::YieldOutsideIterator),
            None => return Err(SemanticError::InvalidState),
        };
        if exprs.len() != yields.len() {
            return Err(SemanticError::YieldCountMismatch {
                expected: yields.len(),
                got: exprs.len(),
            });
        }
        let cvt = self.cur_cvt.outputs.clone();
        Ok(Statement::Yield(self.process_results(exprs, yields, &cvt)?))
    }

    fn process_results(
        &mut self,
        exprs: &[ast::SpannedExpression],
        wants: &[TypeSpec],
        cvt: &[bool],
    ) -> Result<Vec<TypedExpression>, SemanticError> {
        exprs
            .iter()
            .zip(wants)
            .zip(cvt)
            .map(|((exp, want), &cvt)| self.process_result(exp, want, cvt))
            .collect()
    }

    /// Process a value the routine returns or signals, whose callers receive it as type `want`.
    /// A value in a `cvt` position has the cluster's rep, and is viewed as `want` on its way out
    /// (CLU §13.3).
    fn process_result(
        &mut self,
        exp: &ast::SpannedExpression,
        want: &TypeSpec,
        cvt: bool,
    ) -> Result<TypedExpression, SemanticError> {
        let inside = self.inside_type(want, cvt)?;
        let value = self.process_expression_of_type(exp, &inside)?;
        Ok(up_if_cvt(value, want, cvt))
    }

    /// The type the routine's body sees for a result or exception value that callers see as
    /// `outside`: the cluster's rep when the heading declares it `cvt` (CLU §13.3).
    fn inside_type(&self, outside: &TypeSpec, cvt: bool) -> Result<TypeSpec, SemanticError> {
        if !cvt {
            return Ok(outside.clone());
        }
        self.cur_rep().cloned().ok_or(SemanticError::InvalidState)
    }

    /// `signal name(values)` names one of the routine's exceptions, with values of its types, or
    /// `failure` with one string (§12.1).
    fn process_signal(
        &mut self,
        name: &str,
        values: &[ast::SpannedExpression],
    ) -> Result<Statement, SemanticError> {
        let Some(signals) = self.cur_signals else {
            return Err(SemanticError::InvalidState);
        };
        let types = resolve_signal_types(signals, name)?;
        if values.len() != types.len() {
            return Err(SemanticError::SignalCountMismatch {
                name: name.to_owned(),
                expected: types.len(),
                got: values.len(),
            });
        }
        // `failure` isn't in the heading, and its value is never `cvt`.
        let cvt = self.cur_cvt.signals.get(name).cloned().unwrap_or_default();
        let values = values
            .iter()
            .zip(types)
            .enumerate()
            .map(|(i, (exp, want))| {
                self.process_result(exp, want, cvt.get(i).copied().unwrap_or(false))
            })
            .collect::<Result<_, _>>()?;
        Ok(Statement::Signal {
            name: name.to_owned(),
            values,
        })
    }

    /// `exit name(values)` raises `name` directly to the closest enclosing explicit `when` handler
    /// (§12.4).
    fn process_exit(
        &mut self,
        name: &str,
        values: &[ast::SpannedExpression],
    ) -> Result<Statement, SemanticError> {
        let values = values
            .iter()
            .map(|exp| self.process_expression(exp))
            .collect::<Result<Vec<_>, _>>()?;
        let types: Vec<_> = values.iter().map(|value| value.typ.clone()).collect();
        self.exit_target(name, &types)?;
        Ok(Statement::Exit {
            name: name.to_owned(),
            values,
        })
    }

    /// Lower `statement resignal name, ...` into an `except` statement with one `when` handler
    /// per name (§12.3).
    fn process_resignal(
        &mut self,
        statement: &ast::SpannedStatement,
        names: &ast::Spanned<Vec<String>>,
    ) -> Result<Statement, SemanticError> {
        let Some(signals) = self.cur_signals else {
            return Err(SemanticError::InvalidState);
        };
        let mut seen = HashSet::with_capacity(names.node.len());
        let mut resolved = Vec::with_capacity(names.node.len());
        for name in &names.node {
            if !seen.insert(name.as_str()) {
                return Err(SemanticError::DuplicateResignal(name.clone()).at(names.span));
            }
            let types =
                resolve_signal_types(signals, name).map_err(|error| error.at(names.span))?;
            // The implicit handler declares the heading's types, so a `cvt` value is the rep
            // inside the routine and is converted again as it is signalled (§12.3, §13.3).
            let cvt = self.cur_cvt.signals.get(name).cloned().unwrap_or_default();
            let cvt: Vec<bool> = (0..types.len())
                .map(|i| cvt.get(i).copied().unwrap_or(false))
                .collect();
            let inside = types
                .iter()
                .zip(&cvt)
                .map(|(typ, &cvt)| self.inside_type(typ, cvt))
                .collect::<Result<Vec<_>, _>>()?;
            resolved.push((name.clone(), types, inside, cvt));
        }

        let (statement, frame) = self.with_handler_frame(
            names.node.iter().cloned().map(|name| (vec![name], false)),
            false,
            |analyzer| {
                analyzer
                    .process_statement(&statement.node)
                    .map_err(|error| error.at(statement.span))
            },
        )?;

        let mut handlers = Vec::with_capacity(resolved.len());
        for ((name, types, inside, cvt), entry) in resolved.into_iter().zip(frame.handlers) {
            check_handler_types(&inside, &entry.caught).map_err(|error| error.at(names.span))?;
            let mut vars = Vec::with_capacity(types.len());
            let mut values = Vec::with_capacity(types.len());
            for (index, ((typ, inside), cvt)) in types.iter().zip(inside).zip(cvt).enumerate() {
                let var_name = format!("resignal.{index}");
                vars.push((var_name.clone(), inside.clone()));
                let value = TypedExpression {
                    typ: inside,
                    exp: Expression::Primary(Primary::Identifier(var_name)),
                };
                values.push(up_if_cvt(value, typ, cvt));
            }
            handlers.push(WhenHandler {
                names: vec![name.clone()],
                args: HandlerArgs::Vars(vars),
                body: Body {
                    statements: vec![Statement::Signal { name, values }],
                },
            });
        }

        Ok(Statement::Except {
            statement: Box::new(statement),
            handlers,
            others: None,
        })
    }

    fn process_except(
        &mut self,
        statement: &ast::SpannedStatement,
        handlers: &[ast::Spanned<ast::WhenHandler>],
        others: Option<&ast::Spanned<ast::OthersHandler>>,
    ) -> Result<Statement, SemanticError> {
        let before = self.assigned.clone();
        // The attached statement is not a scoping unit (§8.1), so declarations in it remain
        // visible in the handlers and after the `except` statement.
        let (statement, frame) = self.with_handler_frame(
            handlers.iter().map(|handler| {
                let accepts_exit = matches!(handler.node.args, ast::HandlerArgs::Decls(_));
                (handler.node.names.clone(), accepts_exit)
            }),
            others.is_some(),
            |analyzer| {
                analyzer
                    .process_statement(&statement.node)
                    .map_err(|error| error.at(statement.span))
            },
        )?;
        check_duplicate_handlers(handlers)?;
        let mut after = Join::default();
        if !statement.terminates() {
            after.include(&self.assigned);
        }
        let mut resolved_handlers = Vec::with_capacity(handlers.len());
        for (handler, entry) in handlers.iter().zip(frame.handlers) {
            let reachable = entry.incoming.0.is_some();
            self.enter_handler(entry.incoming, &before);
            let resolved = self
                .process_when_handler(&handler.node, &entry.caught)
                .map_err(|error| error.at(handler.span))?;
            if reachable {
                after.fallthrough(&resolved.body, &self.assigned);
            }
            resolved_handlers.push(resolved);
        }
        let others = if let Some(handler) = others {
            let incoming = frame.others.unwrap();
            let reachable = incoming.0.is_some();
            self.enter_handler(incoming, &before);
            let resolved = self
                .process_others_handler(&handler.node)
                .map_err(|error| error.at(handler.span))?;
            if reachable {
                after.fallthrough(&resolved.body, &self.assigned);
            }
            Some(resolved)
        } else {
            None
        };
        self.assigned = after.0.unwrap_or(before);
        Ok(Statement::Except {
            statement: Box::new(statement),
            handlers: resolved_handlers,
            others,
        })
    }

    fn enter_handler(&mut self, incoming: Join, before: &HashSet<String>) {
        // A nested block can have locals that have gone out of scope at the handler.
        let mut assigned = incoming.0.unwrap_or_else(|| before.clone());
        assigned.retain(|name| self.in_scope(name));
        self.assigned = assigned;
    }

    fn process_when_handler(
        &mut self,
        handler: &ast::WhenHandler,
        caught: &[(String, Vec<TypeSpec>)],
    ) -> Result<WhenHandler, SemanticError> {
        let (args, body) = self.with_scope(|analyzer| {
            let args = match &handler.args {
                ast::HandlerArgs::Decls(decls) => {
                    // Follow `process_heading` so handler body equates are visible in the
                    // handler's declaration types (§8.3) while handler variables cannot shadow or
                    // be used in equates.
                    for decl in decls {
                        for name in &decl.names {
                            analyzer.bind_variable(name, TypeSpec::Null)?;
                        }
                    }
                    analyzer.process_equates(&handler.body.equates)?;
                    let mut vars = Vec::new();
                    for decl in decls {
                        let decl = analyzer.process_declaration(decl)?;
                        for name in &decl.names {
                            analyzer.insert_variable_binding(name.clone(), decl.typ.clone());
                            analyzer.assigned.insert(name.clone());
                            vars.push((name.clone(), decl.typ.clone()));
                        }
                    }
                    let expected: Vec<_> = vars.iter().map(|(_, typ)| typ.clone()).collect();
                    check_handler_types(&expected, caught)?;
                    HandlerArgs::Vars(vars)
                }
                ast::HandlerArgs::Ignored => {
                    analyzer.process_equates(&handler.body.equates)?;
                    HandlerArgs::Ignored
                }
            };
            let statements = analyzer.process_statements(&handler.body.statements)?;
            Ok((args, Body { statements }))
        })?;
        Ok(WhenHandler {
            names: handler.names.clone(),
            args,
            body,
        })
    }

    fn process_others_handler(
        &mut self,
        handler: &ast::OthersHandler,
    ) -> Result<OthersHandler, SemanticError> {
        self.with_scope(|analyzer| {
            if let Some((name, _)) = &handler.var {
                analyzer.bind_variable(name, TypeSpec::Null)?;
            }
            analyzer.process_equates(&handler.body.equates)?;
            let var = if let Some((name, typ)) = &handler.var {
                let typ = analyzer.process_typespec(typ)?;
                check_expression_type(&typ, &TypeSpec::String)?;
                analyzer.insert_variable_binding(name.clone(), typ);
                analyzer.assigned.insert(name.clone());
                Some(name.clone())
            } else {
                None
            };
            let statements = analyzer.process_statements(&handler.body.statements)?;
            Ok(OthersHandler {
                var,
                body: Body { statements },
            })
        })
    }

    fn process_initialize_variable(
        &mut self,
        name: &str,
        typ: &ast::TypeSpec,
        exp: &ast::SpannedExpression,
    ) -> Result<Statement, SemanticError> {
        self.ensure_no_lexical_binding(name)?;
        let typ = self.process_typespec(typ)?;
        self.bind_variable(name, typ.clone())?;
        let initializer = self.process_expression(exp)?;
        let initializer = self.include(initializer, &typ)?;
        Ok(Statement::InitializeVariable {
            name: name.to_owned(),
            typ,
            exp: initializer,
        })
    }

    fn process_decl(
        &mut self,
        vars: &[String],
        typ: &ast::TypeSpec,
    ) -> Result<Statement, SemanticError> {
        let typ = self.process_typespec(typ)?;
        for v in vars {
            self.bind_variable(v, typ.clone())?;
        }
        Ok(Statement::Decl {
            vars: vars.to_vec(),
            typ,
        })
    }

    fn process_assign(
        &mut self,
        name: &str,
        exp: &ast::SpannedExpression,
    ) -> Result<Statement, SemanticError> {
        let typ = self.resolve_assignable_var(name)?;
        let initializer = self.process_expression(exp)?;
        let initializer = self.include(initializer, &typ)?;
        Ok(Statement::Assign {
            name: name.to_owned(),
            exp: initializer,
        })
    }

    fn process_element_update(
        &mut self,
        target: &ast::Primary,
        index: &ast::SpannedExpression,
        value: &ast::SpannedExpression,
    ) -> Result<Statement, SemanticError> {
        let target = self.process_primary(target)?;
        let op = self.resolve_type_operation(target.typ.clone(), "store", &[])?;
        check_argument_count(&op, 3, op.args().len())?;
        let target = self.include(target, &op.args()[0])?;
        let index = self.process_expression_of_type(index, &op.args()[1])?;
        let value = self.process_expression_of_type(value, &op.args()[2])?;
        self.record_operation_call(&op);
        Ok(op.into_call(vec![target, index, value]).into_statement())
    }

    fn process_field_update(
        &mut self,
        target: &ast::Primary,
        name: &str,
        value: &ast::SpannedExpression,
    ) -> Result<Statement, SemanticError> {
        let target = self.process_primary(target)?;
        let op = match &target.typ {
            TypeSpec::Cluster(_) | TypeSpec::Parameter(_) => {
                self.resolve_type_operation(target.typ.clone(), &format!("set_{name}"), &[])?
            }
            typ => TypeOperation::Builtin(resolve_component_set(typ, name)?),
        };
        check_argument_count(&op, 2, op.args().len())?;
        let target = self.include(target, &op.args()[0])?;
        let value = self.process_expression_of_type(value, &op.args()[1])?;
        self.record_operation_call(&op);
        Ok(op.into_call(vec![target, value]).into_statement())
    }

    fn process_multi_assign(
        &mut self,
        names: &[String],
        exps: &[ast::SpannedExpression],
    ) -> Result<Statement, SemanticError> {
        // Check arity before resolving targets or evaluating expressions, matching `process_return`
        // and `process_call_arguments`.
        check_assignment_count(names.len(), exps.len())?;
        let target_types = self.resolve_assignment_targets(names)?;
        let expressions = exps
            .iter()
            .zip(&target_types)
            .map(|(exp, want)| self.process_expression_of_type(exp, want))
            .collect::<Result<_, _>>()?;
        Ok(Statement::MultiAssign {
            names: names.to_vec(),
            exps: expressions,
        })
    }

    /// Resolve and validate the left-hand targets of a multiple assignment left to right.
    fn resolve_assignment_targets(&self, names: &[String]) -> Result<Vec<TypeSpec>, SemanticError> {
        let mut seen = HashSet::with_capacity(names.len());
        let mut types = Vec::with_capacity(names.len());
        for name in names {
            let typ = self.resolve_assignable_var(name)?;
            if !seen.insert(name.as_str()) {
                return Err(SemanticError::DuplicateAssignmentTarget(name.clone()));
            }
            types.push(typ);
        }
        Ok(types)
    }

    fn process_multi_assign_invocation(
        &mut self,
        names: &[String],
        target: &ast::Primary,
        args: &[ast::SpannedExpression],
    ) -> Result<Statement, SemanticError> {
        let call = self.process_call(target, args, CallKind::Procedure)?;
        check_assignment_count(names.len(), call.returns().len())?;
        let target_types = self.resolve_assignment_targets(names)?;
        self.check_result_types(call.returns(), &target_types)?;
        Ok(call.into_multi_assign(names.to_vec()))
    }

    fn process_decl_init_invocation(
        &mut self,
        decls: &[ast::Decl],
        target: &ast::Primary,
        args: &[ast::SpannedExpression],
    ) -> Result<Statement, SemanticError> {
        let mut seen = HashSet::new();
        let mut vars = vec![];
        for decl in decls {
            for name in &decl.names {
                self.ensure_no_lexical_binding(name)?;
                if !seen.insert(name.as_str()) {
                    return Err(SemanticError::DuplicateSymbol(name.clone()));
                }
            }
            let typ = self.process_typespec(&decl.typ)?;
            vars.extend(decl.names.iter().map(|name| (name.clone(), typ.clone())));
        }
        for (name, typ) in &vars {
            self.bind_variable(name, typ.clone())?;
        }
        let call = self.process_call(target, args, CallKind::Procedure)?;
        check_assignment_count(vars.len(), call.returns().len())?;
        let var_types: Vec<TypeSpec> = vars.iter().map(|(_, typ)| typ.clone()).collect();
        self.check_result_types(call.returns(), &var_types)?;
        let names = vars.iter().map(|(name, _)| name.clone()).collect();
        Ok(Statement::DeclInit {
            vars,
            assign: Box::new(call.into_multi_assign(names)),
        })
    }

    fn process_if(
        &mut self,
        condition: &ast::SpannedExpression,
        then: &ast::Body,
        else_: Option<&ast::Body>,
    ) -> Result<Statement, SemanticError> {
        let cond = self.process_expression(condition)?;
        check_expression_type(&cond.typ, &TypeSpec::Bool)?;
        let before = self.assigned.clone();
        let mut after = Join::default();
        let then = self.process_body(then)?;
        after.fallthrough(&then, &self.assigned);
        self.assigned.clone_from(&before);
        let else_ = else_.map(|b| self.process_body(b)).transpose()?;
        if let Some(body) = &else_ {
            after.fallthrough(body, &self.assigned);
        } else {
            after.include(&before);
        }
        self.assigned = after.0.unwrap_or(before);
        Ok(Statement::If {
            condition: cond,
            then,
            else_,
        })
    }

    fn process_tagcase(
        &mut self,
        subject: &ast::SpannedExpression,
        arms: &[ast::Spanned<ast::TagArm>],
        others: Option<&ast::Spanned<ast::Body>>,
    ) -> Result<Statement, SemanticError> {
        let span = subject.span;
        let subject = self.process_expression(subject)?;
        let (TypeSpec::Oneof(tags) | TypeSpec::Variant(tags)) = &subject.typ else {
            return Err(SemanticError::NotATaggedUnion(subject.typ.to_string()).at(span));
        };
        let tags = Arc::clone(tags);
        let mut covered = vec![false; tags.as_slice().len()];
        let mut resolved = Vec::with_capacity(arms.len());
        let before = self.assigned.clone();
        let mut after = Join::default();
        for arm in arms {
            self.assigned.clone_from(&before);
            let resolved_arm = self
                .process_tag_arm(&subject.typ, &tags, &mut covered, &arm.node)
                .map_err(|error| error.at(arm.span))?;
            after.fallthrough(&resolved_arm.body, &self.assigned);
            resolved.push(resolved_arm);
        }
        self.assigned.clone_from(&before);
        let uncovered = tags.iter().zip(&covered).find(|(_, &covered)| !covered);
        let others = match (others, uncovered) {
            (Some(others), Some(_)) => Some(
                self.process_body(&others.node)
                    .map_err(|error| error.at(others.span))?,
            ),
            (Some(others), None) => {
                return Err(
                    SemanticError::UnreachableOthers(subject.typ.to_string()).at(others.span)
                )
            }
            (None, Some((field, _))) => {
                return Err(SemanticError::MissingTag {
                    typ: subject.typ.to_string(),
                    name: field.name.clone(),
                })
            }
            (None, None) => None,
        };
        if let Some(body) = &others {
            after.fallthrough(body, &self.assigned);
        }
        self.assigned = after.0.unwrap_or(before);
        Ok(Statement::TagCase {
            subject,
            arms: resolved,
            others,
        })
    }

    /// Resolve one arm's tags, marking each in `covered`, and analyze the arm in its own scope.
    fn process_tag_arm(
        &mut self,
        typ: &TypeSpec,
        tags: &Fields,
        covered: &mut [bool],
        arm: &ast::TagArm,
    ) -> Result<TagArm, SemanticError> {
        let mut indices = Vec::with_capacity(arm.tags.len());
        for name in &arm.tags {
            let index = tags
                .position(name)
                .ok_or_else(|| SemanticError::UnknownTag {
                    typ: typ.to_string(),
                    name: name.clone(),
                })?;
            if std::mem::replace(&mut covered[index], true) {
                return Err(SemanticError::DuplicateTag(name.clone()));
            }
            indices.push(index);
        }
        self.with_scope(|analyzer| {
            // The arm's scope starts at `tag` (§8.1), so the binding's type can use the body's
            // equates. Bind the name first so that no equate can reuse it, as `when` handlers do.
            if let Some((name, _)) = &arm.binding {
                analyzer.bind_variable(name, TypeSpec::Null)?;
            }
            analyzer.process_equates(&arm.body.equates)?;
            let binding = match &arm.binding {
                Some((name, typ)) => {
                    let typ = analyzer.process_typespec(typ)?;
                    for &index in &indices {
                        check_expression_type(&typ, &tags.as_slice()[index].typ)?;
                    }
                    analyzer.insert_variable_binding(name.clone(), typ.clone());
                    analyzer.assigned.insert(name.clone());
                    Some((name.clone(), typ))
                }
                None => None,
            };
            let statements = analyzer.process_statements(&arm.body.statements)?;
            Ok(TagArm {
                tags: indices,
                binding,
                body: Body { statements },
            })
        })
    }

    fn process_for(
        &mut self,
        bindings: &ast::ForBindings,
        call: &ast::Spanned<ast::Primary>,
        body: &ast::Body,
    ) -> Result<Statement, SemanticError> {
        self.with_scope(|analyzer| {
            let vars = match bindings {
                ast::ForBindings::Declarations(decls) => {
                    analyzer.process_heading_equates(decls, &body.equates)?;
                    let mut vars = vec![];
                    for decl in decls {
                        let typ = analyzer.process_typespec(&decl.typ)?;
                        for name in &decl.names {
                            analyzer.insert_variable_binding(name.clone(), typ.clone());
                            vars.push((name.clone(), typ.clone()));
                        }
                    }
                    vars
                }
                ast::ForBindings::Existing(names) => {
                    analyzer.process_equates(&body.equates)?;
                    let types = analyzer.resolve_assignment_targets(names)?;
                    names.iter().cloned().zip(types).collect()
                }
            };
            let ast::Primary::Invocation { target, args } = &call.node else {
                return Err(SemanticError::Unsupported(
                    "expected an iterator invocation".to_owned(),
                ));
            };
            let call = analyzer
                .process_call(target, args, CallKind::Iterator)
                .map_err(|error| error.at(call.span))?;
            let results = call.returns();
            if vars.len() != results.len() {
                return Err(SemanticError::ForVariableCountMismatch {
                    expected: results.len(),
                    got: vars.len(),
                });
            }
            for ((_, typ), yielded) in vars.iter().zip(results) {
                analyzer.check_inclusion(yielded, typ)?;
            }
            let (iterator, args) = match call {
                Call::Indirect { target, args, .. } => (IteratorTarget::Indirect(target), args),
                Call::Routine { name, args, .. } => (IteratorTarget::Routine(name), args),
                Call::Builtin { op, args } => (IteratorTarget::Builtin(op), args),
            };
            let before = analyzer.assigned.clone();
            analyzer
                .assigned
                .extend(vars.iter().map(|(name, _)| name.clone()));
            analyzer.loop_depth += 1;
            let statements = analyzer.process_statements(&body.statements);
            analyzer.loop_depth -= 1;
            analyzer.assigned = before;
            Ok(Statement::For {
                declares: matches!(bindings, ast::ForBindings::Declarations(_)),
                vars,
                iterator,
                args,
                body: Body {
                    statements: statements?,
                },
            })
        })
    }

    fn process_while(
        &mut self,
        condition: &ast::SpannedExpression,
        body: &ast::Body,
    ) -> Result<Statement, SemanticError> {
        let cond = self.process_expression(condition)?;
        check_expression_type(&cond.typ, &TypeSpec::Bool)?;
        // Outer bindings can only gain assignments, and the loop may run zero times.
        let before = self.assigned.clone();
        self.loop_depth += 1;
        let body = self.process_body(body);
        self.loop_depth -= 1;
        self.assigned = before;
        Ok(Statement::While {
            condition: cond,
            body: body?,
        })
    }

    fn process_invocation_statement(
        &mut self,
        target: &ast::Primary,
        args: &[ast::SpannedExpression],
    ) -> Result<Statement, SemanticError> {
        Ok(self
            .process_call(target, args, CallKind::Procedure)?
            .into_statement())
    }

    fn process_statements(
        &mut self,
        statements: &[ast::SpannedStatement],
    ) -> Result<Vec<Statement>, SemanticError> {
        let mut out = Vec::with_capacity(statements.len());
        for s in statements {
            out.push(
                self.process_statement(&s.node)
                    .map_err(|error| error.at(s.span))?,
            );
        }
        Ok(out)
    }

    /// Analyze a nested statement body (block, `if` branch, or `while` body) in its own scope.
    fn process_body(&mut self, ast: &ast::Body) -> Result<Body, SemanticError> {
        self.with_scope(|analyzer| {
            analyzer.process_equates(&ast.equates)?;
            let statements = analyzer.process_statements(&ast.statements)?;
            Ok(Body { statements })
        })
    }

    fn process_expression(
        &mut self,
        ast: &ast::SpannedExpression,
    ) -> Result<TypedExpression, SemanticError> {
        self.process_expression_node(&ast.node)
            .map_err(|error| error.at(ast.span))
    }

    fn process_expression_node(
        &mut self,
        ast: &ast::Expression,
    ) -> Result<TypedExpression, SemanticError> {
        match ast {
            ast::Expression::UnaryExp { op, exp } => {
                let operand = self.process_expression(exp)?;
                self.apply_unary_operator(*op, operand, exp.span)
            }
            ast::Expression::BinaryExp { op, left, right } => {
                let Some(target) = builtins::binary_operation(*op) else {
                    let left = self.process_expression_of_type(left, &TypeSpec::Bool)?;
                    let right = self.process_expression_of_type(right, &TypeSpec::Bool)?;
                    return Ok(TypedExpression {
                        typ: TypeSpec::Bool,
                        exp: Expression::BinaryExp {
                            op: *op,
                            left: Box::new(left),
                            right: Box::new(right),
                        },
                    });
                };
                let left_exp = self.process_expression(left)?;
                let (left_exp, right_want, typ, callee) =
                    self.check_binary_left(target, left_exp, left.span)?;
                let right_exp = self.process_expression_of_type(right, &right_want)?;
                if let Some(callee) = callee {
                    // `a ~= b` is `~(a = b)` (CLU §10.7), so `~` applies to what the call returns.
                    let call = invocation(callee, vec![left_exp, right_exp], typ);
                    return if target.negated {
                        self.apply_unary_operator(ast::UnaryOp::Not, call, None)
                    } else {
                        Ok(call)
                    };
                }
                // A built-in comparison returns a bool, and so does `~` of one.
                Ok(TypedExpression {
                    typ,
                    exp: Expression::BinaryExp {
                        op: *op,
                        left: Box::new(left_exp),
                        right: Box::new(right_exp),
                    },
                })
            }
            ast::Expression::Primary(primary) => self.process_primary(primary),
        }
    }

    fn process_primary(
        &mut self,
        primary: &ast::Primary,
    ) -> Result<TypedExpression, SemanticError> {
        let mut root = primary;
        let mut suffixes = Vec::new();
        loop {
            match root {
                ast::Primary::Invocation { target, args }
                    if !matches!(
                        target.as_ref(),
                        ast::Primary::Identifier(_)
                            | ast::Primary::TypeOperation { .. }
                            | ast::Primary::Force(_)
                    ) =>
                {
                    suffixes.push(PrimarySuffix::Call(args));
                    root = target;
                }
                ast::Primary::Index { target, index } => {
                    suffixes.push(PrimarySuffix::Index(index));
                    root = target;
                }
                ast::Primary::FieldSelection { target, name } => {
                    suffixes.push(PrimarySuffix::Field(name));
                    root = target;
                }
                _ => break,
            }
        }
        let mut current = self.process_primary_root(root)?;
        for suffix in suffixes.into_iter().rev() {
            current = match suffix {
                PrimarySuffix::Call(args) => self
                    .indirect_call(current, args, None, CallKind::Procedure)?
                    .into_expression()?,
                PrimarySuffix::Index(index) => self.apply_index_suffix(current, index)?,
                PrimarySuffix::Field(name) => self.apply_field_suffix(current, name)?,
            };
        }
        Ok(current)
    }

    fn process_primary_root(
        &mut self,
        primary: &ast::Primary,
    ) -> Result<TypedExpression, SemanticError> {
        let typed = |typ, primary| TypedExpression {
            typ,
            exp: Expression::Primary(primary),
        };
        match primary {
            &ast::Primary::BoolLiteral(b) => Ok(typed(TypeSpec::Bool, Primary::BoolLiteral(b))),
            &ast::Primary::IntLiteral(i) => Ok(typed(TypeSpec::Int, Primary::IntLiteral(i))),
            &ast::Primary::RealLiteral(r) => Ok(typed(
                TypeSpec::Real,
                Primary::RealLiteral(check_real_literal(r)?),
            )),
            &ast::Primary::CharLiteral(c) => Ok(typed(TypeSpec::Char, Primary::CharLiteral(c))),
            ast::Primary::StringLiteral(s) => {
                Ok(typed(TypeSpec::String, Primary::StringLiteral(s.clone())))
            }
            ast::Primary::Nil => Ok(typed(TypeSpec::Null, Primary::Nil)),
            ast::Primary::Instance(name, args) => {
                if self.is_value(name) {
                    let index = const_eval::index_expression(name, args)?;
                    let target =
                        self.process_primary_root(&ast::Primary::Identifier(name.clone()))?;
                    return self.apply_index_suffix(target, &index);
                }
                let value = Evaluator::new(self).routine(name, args)?;
                Ok(self.routine_value(value))
            }
            ast::Primary::Identifier(name) => match self.lookup(name) {
                Some(Binding::Variable(typ)) => {
                    let typ = typ.clone();
                    let read = if self.assigned.contains(name) {
                        Primary::Identifier(name.clone())
                    } else {
                        self.raise_failure();
                        Primary::CheckedIdentifier(name.clone())
                    };
                    Ok(typed(typ, read))
                }
                Some(Binding::Constant { value, .. }) => {
                    let allocates = matches!(
                        value,
                        ConstValue::Sequence { .. }
                            | ConstValue::Oneof { .. }
                            | ConstValue::Struct { .. }
                            | ConstValue::Any(_)
                    );
                    let value = value.clone();
                    let expr = value.to_expression();
                    self.record_routines(&value);
                    if allocates {
                        self.raise_failure();
                    }
                    Ok(expr)
                }
                Some(Binding::Type(_)) => Err(SemanticError::NotAValue(name.clone())),
                Some(Binding::TypeSet(_)) => Err(SemanticError::TypeSetAsValue(name.clone())),
                Some(Binding::Deferred(e)) => Err(SemanticError::SignatureConstant(e.clone())),
                Some(Binding::Procedure) => {
                    let value = self.bound_routine_constant(self.cur_cluster_name(), name)?;
                    Ok(self.routine_value(value))
                }
                None => {
                    let value = self.routine_constant(name)?;
                    self.record_external(name)?;
                    Ok(self.routine_value(value))
                }
            },
            ast::Primary::Invocation { target, args } => {
                self.process_invocation_expression(target, args)
            }
            ast::Primary::Index { .. } | ast::Primary::FieldSelection { .. } => {
                unreachable!("suffixes are peeled before process_primary_root")
            }
            ast::Primary::ArrayConstructor {
                typ,
                low_bound,
                vals,
            } => self.process_array_constructor(typ, low_bound.as_deref(), vals),
            ast::Primary::FieldConstructor { typ, fields } => {
                self.process_field_constructor(typ, fields)
            }
            ast::Primary::TypeOperation {
                typ,
                name,
                parameters,
            } => {
                let owner = self.process_typespec(typ)?;
                let value = Evaluator::new(self).operation(&owner, name, parameters)?;
                Ok(self.routine_value(value))
            }
            ast::Primary::Up(operand) => self.process_conversion(operand, Conversion::Up),
            ast::Primary::Down(operand) => self.process_conversion(operand, Conversion::Down),
            ast::Primary::Force(typ) => {
                let value = ConstValue::force(self.process_typespec(typ)?);
                Ok(self.routine_value(value))
            }
        }
    }

    /// A routine named as a value, recording the routines it names.
    fn routine_value(&mut self, value: ConstValue) -> TypedExpression {
        self.record_routines(&value);
        value.to_expression()
    }

    /// Declare every routine referenced by a constant, including nested values.
    fn record_routines(&mut self, value: &ConstValue) {
        let mut work = vec![value];
        while let Some(value) = work.pop() {
            match value {
                ConstValue::Routine {
                    routine: RoutineName::Named(callee),
                    ..
                } => {
                    self.record_routine(callee.clone());
                }
                ConstValue::Routine {
                    routine: RoutineName::Instance(_) | RoutineName::Force(_),
                    ..
                } => self.raise_failure(),
                ConstValue::Routine {
                    routine: RoutineName::Builtin(op),
                    ..
                } if op.owner().shared_node().is_some() => self.raise_failure(),
                ConstValue::Sequence { elems, .. } => work.extend(elems.iter()),
                ConstValue::Oneof { payload, .. } => work.push(payload),
                ConstValue::Struct { fields, .. } => work.extend(fields.iter()),
                ConstValue::Any(value) => work.push(value),
                _ => {}
            }
        }
    }

    pub(super) fn parameters(&self, name: &str) -> &[Parameter] {
        self.lib.parameters(name).unwrap_or_default()
    }

    pub(super) fn is_cluster(&self, name: &str) -> bool {
        match self.lookup(name) {
            Some(Binding::Type(TypeSpec::Cluster(c))) => c.name == name,
            None => self.module_clusters.contains_key(name) || self.lib.cluster(name).is_some(),
            _ => false,
        }
    }

    pub(super) fn is_value(&self, name: &str) -> bool {
        matches!(
            self.lookup(name),
            Some(Binding::Variable(_) | Binding::Constant { .. } | Binding::Deferred(_))
        )
    }

    pub(super) fn forward_cluster(&self, name: &str) -> bool {
        self.defers_constants()
            && self.parameters(name).is_empty()
            && (self.lib.parameters(name).is_some()
                || self.module_clusters.get(name) == Some(&true))
    }

    pub(super) fn bound_cluster(
        &self,
        cluster: Option<&str>,
        name: &str,
    ) -> Option<Arc<ClusterType>> {
        let cluster = cluster?;
        if !matches!(self.lookup(name), Some(Binding::Procedure)) {
            return None;
        }
        if let Some(current) = &self.cur_cluster {
            return Some(current.typ.clone());
        }
        // Cluster equates are evaluated together with rep, before entering the body.
        Some(Arc::new(ClusterType {
            name: cluster.into(),
            actuals: self
                .parameters(cluster)
                .iter()
                .map(Parameter::symbolic)
                .collect(),
        }))
    }

    pub(super) fn exported_operation(
        &self,
        cluster: &str,
        name: &str,
    ) -> Result<&'lib ClusterRoutine, SemanticError> {
        self.lib
            .cluster(cluster)
            .and_then(|r| r.get(name))
            .filter(|r| r.exported)
            .ok_or_else(|| SemanticError::UnknownOperation {
                typ: cluster.into(),
                name: name.into(),
            })
    }

    pub(super) fn instantiate(
        &self,
        evaluator: &Evaluator,
        owner: Option<Arc<ClusterType>>,
        name: &str,
        actuals: Vec<Actual>,
        span: Option<SourceSpan>,
    ) -> Result<ConstValue, SemanticError> {
        let (qualified, typ) = if let Some(c) = &owner {
            let routine = self
                .lib
                .cluster(&c.name)
                .and_then(|r| r.get(name))
                .ok_or_else(|| SemanticError::UnknownOperation {
                    typ: c.name.clone(),
                    name: name.into(),
                })?;
            (format!("{}${name}", c.name), routine.signature.value_type())
        } else {
            let typ = self.unbound_routine(name)?.typ();
            match self.lookup(name) {
                None => self.record_external(name)?,
                Some(Binding::Procedure) => {}
                _ => return Err(SemanticError::NotCallable(name.into())),
            }
            (name.to_owned(), typ)
        };
        let mut bindings = vec![];
        if let Some(c) = &owner {
            bindings.extend(self.parameters(&c.name).iter().zip(&c.actuals));
        }
        bindings.extend(self.parameters(&qualified).iter().zip(&actuals));
        let operations = evaluator.check_requirements(&qualified, &bindings, span)?;
        self.record_operations(&operations);
        let fingerprint = self.fingerprint(&qualified, &bindings, &typ);
        let typ = super::instance::substitute(&typ, &bindings);
        let instance = Instance {
            operations,
            fingerprint,
            name: qualified,
            enclosing: owner.filter(|c| !c.actuals.is_empty()),
            actuals,
        };
        Ok(ConstValue::Routine {
            typ,
            routine: RoutineName::Instance(Arc::new(instance)),
        })
    }

    fn require_instance(&self, name: &str) -> Result<(), SemanticError> {
        if self.lib.parameters(name).is_some() || self.module_clusters.get(name) == Some(&true) {
            return Err(SemanticError::MissingParameters(name.to_owned()));
        }
        Ok(())
    }

    /// Top-level routine `name` as a value.
    pub(super) fn routine_constant(&self, name: &str) -> Result<ConstValue, SemanticError> {
        self.require_instance(name)?;
        Ok(self.named_routine(self.unbound_routine(name)?))
    }

    fn named_routine(&self, value: ConstValue) -> ConstValue {
        if let ConstValue::Routine {
            routine: RoutineName::Named(callee),
            ..
        } = &value
        {
            self.record_routine(callee.clone());
        }
        value
    }

    pub(super) fn record_routine(&self, callee: Callee) {
        self.invocations.borrow_mut().insert(callee);
    }

    fn unbound_routine(&self, name: &str) -> Result<ConstValue, SemanticError> {
        let (definition, target) = self
            .lib
            .resolve(name)
            .ok_or_else(|| SemanticError::UndefinedSymbol(name.to_owned()))?;
        let (args, results, signals, convention, kind) = match definition {
            Abstraction::Proc {
                args,
                returns,
                signals,
                convention,
                ..
            } => (args, returns, signals, convention, CallKind::Procedure),
            Abstraction::Iter {
                args,
                yields,
                signals,
                convention,
                ..
            } => (args, yields, signals, convention, CallKind::Iterator),
            _ => return Err(SemanticError::UndefinedSymbol(name.to_owned())),
        };
        if *convention != super::library::Convention::Native {
            return Err(SemanticError::Unsupported(
                "foreign routine as a value".into(),
            ));
        }
        Ok(named_constant(
            RoutineName::Named(Callee::top_level(name, target)),
            kind,
            args,
            results,
            signals,
        ))
    }

    /// A name that a scope binds as a routine, as a value: an operation of `cluster`, or else the
    /// current routine's own name.
    pub(super) fn bound_routine_constant(
        &self,
        cluster: Option<&str>,
        name: &str,
    ) -> Result<ConstValue, SemanticError> {
        let Some(cluster) = cluster else {
            return self.routine_constant(name);
        };
        let routine = self
            .lib
            .cluster(cluster)
            .and_then(|r| r.get(name))
            .ok_or(SemanticError::InvalidState)?;
        self.require_instance(&format!("{cluster}${name}"))?;
        if let Some(c) = self
            .bound_cluster(Some(cluster), name)
            .filter(|c| !c.actuals.is_empty())
        {
            return self.instantiate(&Evaluator::new(self), Some(c), name, vec![], None);
        }
        Ok(self.named_routine(cluster_constant(cluster, name, routine)))
    }

    /// `owner$name` as a value.
    pub(super) fn operation_constant(
        &self,
        evaluator: &Evaluator,
        owner: &TypeSpec,
        name: &str,
        parameters: &[ast::Spanned<ast::Constant>],
    ) -> Result<ConstValue, SemanticError> {
        if let TypeSpec::Cluster(cluster) = owner {
            let routine = self.cluster_operation(&cluster.name, name, parameters)?;
            return Ok(self.named_routine(cluster_constant(&cluster.name, name, routine)));
        }
        let op = self.builtin_value(evaluator, owner, name, parameters.len())?;
        Ok(ConstValue::Routine {
            typ: op.value_type(),
            routine: RoutineName::Builtin(Arc::new(op)),
        })
    }

    /// Record a name the current routine refers to externally, rejecting one it binds locally
    /// (CLU §8.1). Equate evaluation only borrows the analyzer, so this does too.
    pub(super) fn record_external(&self, name: &str) -> Result<(), SemanticError> {
        if self.proc_local_names.contains(name) {
            return Err(SemanticError::DuplicateSymbol(name.to_owned()));
        }
        self.proc_external_refs.borrow_mut().insert(name.to_owned());
        Ok(())
    }

    /// Analyze `up(operand)` or `down(operand)` (CLU §10.10). This is kept out of
    /// `process_primary_root`, which recursion through nested calls goes through, so that its
    /// locals don't enlarge that function's stack frame.
    fn process_conversion(
        &mut self,
        operand: &ast::SpannedExpression,
        conversion: Conversion,
    ) -> Result<TypedExpression, SemanticError> {
        // `cur_outputs` is only set in a routine's body, so this also rejects a cluster's own
        // variable initializers, which are outside its operations (CLU §10.10).
        let cluster = self
            .cur_cluster
            .as_ref()
            .filter(|_| self.cur_outputs.is_some())
            .ok_or(SemanticError::ConversionOutsideClusterRoutine(
                conversion.keyword(),
            ))?;
        let abstract_typ = TypeSpec::Cluster(cluster.typ.clone());
        let rep = cluster.rep.clone();
        Ok(match conversion {
            Conversion::Up => TypedExpression {
                exp: Expression::Up(Box::new(self.process_expression_of_type(operand, &rep)?)),
                typ: abstract_typ,
            },
            Conversion::Down => TypedExpression {
                exp: Expression::Down(Box::new(
                    self.process_expression_of_type(operand, &abstract_typ)?,
                )),
                typ: rep,
            },
        })
    }

    fn apply_index_suffix(
        &mut self,
        target: TypedExpression,
        index: &ast::SpannedExpression,
    ) -> Result<TypedExpression, SemanticError> {
        let op = self.resolve_type_operation(target.typ.clone(), "fetch", &[])?;
        check_argument_count(&op, 2, op.args().len())?;
        let target = self.include(target, &op.args()[0])?;
        let index = self.process_expression_of_type(index, &op.args()[1])?;
        self.record_operation_call(&op);
        op.into_call(vec![target, index]).into_expression()
    }

    /// Check an array or sequence constructor (CLU §10.6.1, §10.6.2). The type must name an
    /// array or sequence type, and every element must have its element type. An array's low
    /// bound must be an int, and a sequence takes none.
    fn process_array_constructor(
        &mut self,
        typ: &ast::TypeSpec,
        low_bound: Option<&ast::SpannedExpression>,
        vals: &[ast::SpannedExpression],
    ) -> Result<TypedExpression, SemanticError> {
        let resolved = self.process_typespec(typ)?;
        let elem_type = match resolved {
            TypeSpec::Array(elem_type) => elem_type,
            TypeSpec::Sequence(elem_type) => {
                return self.process_sequence_constructor(elem_type, low_bound, vals)
            }
            _ => {
                return Err(SemanticError::TypeMismatch(
                    resolved.to_string(),
                    "Array or Sequence".to_string(),
                ))
            }
        };
        let low_bound = low_bound
            .map(|low| self.process_expression_of_type(low, &TypeSpec::Int))
            .transpose()?
            .map(Box::new);
        let vals = vals
            .iter()
            .map(|val| self.process_expression_of_type(val, &elem_type))
            .collect::<Result<_, _>>()?;
        let elem_type_val = elem_type.as_ref().clone();
        self.raise_failure();
        Ok(TypedExpression {
            typ: TypeSpec::Array(elem_type),
            exp: Expression::Primary(Primary::ArrayConstructor {
                elem_type: elem_type_val,
                low_bound,
                vals,
            }),
        })
    }

    fn process_sequence_constructor(
        &mut self,
        elem_type: Arc<TypeSpec>,
        low_bound: Option<&ast::SpannedExpression>,
        vals: &[ast::SpannedExpression],
    ) -> Result<TypedExpression, SemanticError> {
        if let Some(low) = low_bound {
            return Err(SemanticError::SequenceLowBound.at(low.span));
        }
        let vals = vals
            .iter()
            .map(|val| self.process_expression_of_type(val, &elem_type))
            .collect::<Result<_, _>>()?;
        let elem_type_val = elem_type.as_ref().clone();
        self.raise_failure();
        Ok(TypedExpression {
            typ: TypeSpec::Sequence(elem_type),
            exp: Expression::Primary(Primary::SequenceConstructor {
                elem_type: elem_type_val,
                vals,
            }),
        })
    }

    /// Check a record or struct constructor (CLU §10.6.3, §10.6.4). The type must be a record or
    /// struct, every field of that type must be named exactly once, and each group's value must
    /// match the type of every field in its name list.
    fn process_field_constructor(
        &mut self,
        typ: &ast::TypeSpec,
        fields: &[ast::FieldInit],
    ) -> Result<TypedExpression, SemanticError> {
        let resolved = self.process_typespec(typ)?;
        let (spec_fields, group_indices) = field_groups(&resolved, fields)?;
        let mut resolved_fields = Vec::with_capacity(fields.len());
        for (group, indices) in fields.iter().zip(group_indices) {
            let value = self.process_expression(&group.value)?;
            for &index in &indices {
                self.check_inclusion(&value.typ, &spec_fields.as_slice()[index].typ)
                    .map_err(|error| error.at(group.value.span))?;
            }
            resolved_fields.push(FieldInit { indices, value });
        }
        self.raise_failure();
        Ok(TypedExpression {
            typ: resolved.clone(),
            exp: Expression::Primary(Primary::FieldConstructor {
                typ: resolved,
                fields: resolved_fields,
            }),
        })
    }

    fn process_invocation_expression(
        &mut self,
        target: &ast::Primary,
        args: &[ast::SpannedExpression],
    ) -> Result<TypedExpression, SemanticError> {
        self.process_call(target, args, CallKind::Procedure)?
            .into_expression()
    }

    /// Prefer a direct call for routine names and type operations. Other targets are values.
    fn process_call(
        &mut self,
        target: &ast::Primary,
        args: &[ast::SpannedExpression],
        kind: CallKind,
    ) -> Result<Call<'lib>, SemanticError> {
        let label = match target {
            ast::Primary::TypeOperation { .. } => {
                return self.process_routine_call(target, args, kind)
            }
            ast::Primary::Identifier(name) => {
                if !matches!(
                    self.lookup(name),
                    Some(
                        Binding::Variable(TypeSpec::Procedure(_) | TypeSpec::Iterator(_))
                            | Binding::Constant {
                                typ: TypeSpec::Procedure(_) | TypeSpec::Iterator(_),
                                ..
                            }
                    )
                ) {
                    return self.process_routine_call(target, args, kind);
                }
                Some(name.as_str())
            }
            ast::Primary::Force(_) => Some("force"),
            _ => None,
        };
        let target = self.process_primary(target)?;
        self.indirect_call(target, args, label, kind)
    }

    fn indirect_call(
        &mut self,
        target: TypedExpression,
        args: &[ast::SpannedExpression],
        label: Option<&str>,
        kind: CallKind,
    ) -> Result<Call<'lib>, SemanticError> {
        let signature = match (&target.typ, kind, label) {
            (TypeSpec::Procedure(sig), CallKind::Procedure, _)
            | (TypeSpec::Iterator(sig), CallKind::Iterator, _) => sig,
            (_, CallKind::Iterator, name) => {
                return Err(SemanticError::NotAnIterator(
                    name.unwrap_or("expression").into(),
                ))
            }
            (TypeSpec::Iterator(_), _, Some(name)) => {
                return Err(SemanticError::IteratorCall(name.into()))
            }
            _ => return Err(SemanticError::NotProcedureType(target.typ.to_string())),
        };
        let args =
            self.process_call_arguments(label.unwrap_or("expression"), args, &signature.args)?;
        self.raise_failure();
        for signal in &signature.signals {
            self.raise(&signal.name, &signal.types);
        }
        Ok(Call::Indirect {
            signature: signature.clone(),
            target: Box::new(target),
            args,
        })
    }

    fn process_routine_call(
        &mut self,
        target: &ast::Primary,
        args: &[ast::SpannedExpression],
        kind: CallKind,
    ) -> Result<Call<'lib>, SemanticError> {
        if let ast::Primary::TypeOperation {
            typ,
            name,
            parameters,
        } = target
        {
            let owner = self.process_typespec(typ)?;
            if matches!(owner, TypeSpec::Parameter(_)) || builtins::requires_dispatch(&owner, name)
            {
                let value = Evaluator::new(self).operation(&owner, name, parameters)?;
                let target = self.routine_value(value);
                return self.indirect_call(target, args, Some(name), kind);
            }
            if let TypeSpec::Cluster(cluster) = owner {
                if !cluster.actuals.is_empty()
                    || !self
                        .parameters(&format!("{}${name}", cluster.name))
                        .is_empty()
                {
                    let target = self.process_primary_root(target)?;
                    return self.indirect_call(target, args, Some(name), kind);
                }
                let routine = self.cluster_operation(&cluster.name, name, parameters)?;
                return self.process_cluster_call(&cluster.name, name, routine, kind, args);
            }
            let op = resolve_builtin(&owner, name, parameters, kind)?;
            return self.process_builtin_call(op, args);
        }
        let ast::Primary::Identifier(name) = target else {
            return Err(SemanticError::Unsupported(
                "invocation of a non-identifier target".to_owned(),
            ));
        };
        // A local name hides any procedure of the same name, so the call can't reach it.
        let binding = self.lookup(name);
        if !matches!(binding, None | Some(Binding::Procedure)) {
            return Err(match kind {
                CallKind::Iterator => SemanticError::NotAnIterator(name.clone()),
                CallKind::Procedure => SemanticError::NotCallable(name.clone()),
            });
        }
        let is_external = binding.is_none();
        if !is_external {
            if let Some(cluster) = &self.cur_cluster {
                let cluster = cluster.name.clone();
                let lib = self.lib;
                if let Some(routine) = lib.cluster(&cluster).and_then(|r| r.get(name)) {
                    if self.lib.parameters(&cluster).is_some() {
                        let target = self.process_primary_root(target)?;
                        return self.indirect_call(target, args, Some(name), kind);
                    }
                    return self.process_cluster_call(&cluster, name, routine, kind, args);
                }
            }
        }
        self.require_instance(name)?;
        let (definition, target) = self
            .lib
            .resolve(name)
            .ok_or_else(|| SemanticError::UndefinedSymbol(name.to_owned()))?;
        let (formals, results, signals) = match definition {
            Abstraction::Proc {
                args,
                returns,
                signals,
                ..
            } => {
                if kind == CallKind::Iterator {
                    return Err(SemanticError::NotAnIterator(name.clone()));
                }
                (args, returns, signals)
            }
            Abstraction::Iter {
                args,
                yields,
                signals,
                ..
            } => {
                if kind == CallKind::Procedure {
                    return Err(SemanticError::IteratorCall(name.clone()));
                }
                (args, yields, signals)
            }
            _ => return Err(SemanticError::UndefinedSymbol(name.clone())),
        };
        if is_external {
            self.record_external(name)?;
        }
        let args = self.process_call_arguments(name, args, formals)?;
        let callee = Callee::top_level(name, target);
        let name = callee.key();
        self.record_routine(callee);
        self.raise_failure();
        for signal in signals {
            self.raise(&signal.name, &signal.types);
        }
        Ok(Call::Routine {
            name,
            args,
            results,
        })
    }

    /// Check the arguments of a call to built-in operation `op`.
    fn process_builtin_call(
        &mut self,
        op: ResolvedOp,
        args: &[ast::SpannedExpression],
    ) -> Result<Call<'lib>, SemanticError> {
        let args = self.process_call_arguments(&op, args, op.args())?;
        self.raise_op(&op);
        Ok(Call::Builtin { op, args })
    }

    /// Check a call to a cluster procedure or iterator.
    fn process_cluster_call(
        &mut self,
        cluster: &str,
        name: &str,
        routine: &'lib ClusterRoutine,
        kind: CallKind,
        args: &[ast::SpannedExpression],
    ) -> Result<Call<'lib>, SemanticError> {
        let qualified = format!("{cluster}${name}");
        self.require_instance(&qualified)?;
        let results = match (&routine.signature.outputs, kind) {
            (Outputs::Returns(types), CallKind::Procedure)
            | (Outputs::Yields(types), CallKind::Iterator) => types,
            (Outputs::Returns(_), _) => return Err(SemanticError::NotAnIterator(qualified)),
            (Outputs::Yields(_), _) => return Err(SemanticError::IteratorCall(qualified)),
        };
        let args = self.process_call_arguments(&qualified, args, &routine.signature.args)?;
        self.record_cluster_call(cluster, name, routine);
        Ok(Call::Routine {
            name: qualified,
            args,
            results,
        })
    }

    fn record_cluster_call(&mut self, cluster: &str, name: &str, routine: &ClusterRoutine) {
        self.record_routine(Callee::operation(cluster, name));
        self.raise_failure();
        for signal in &routine.signature.signals {
            self.raise(&signal.name, &signal.types);
        }
    }

    /// Record a call of `op` the way `process_call` records an explicit `T$name(...)`.
    fn record_operation_call(&mut self, op: &TypeOperation) {
        match op {
            TypeOperation::Builtin(op) => self.raise_op(op),
            TypeOperation::Indirect(_, _, signature) => {
                self.raise_failure();
                for signal in &signature.signals {
                    self.raise(&signal.name, &signal.types);
                }
            }
            TypeOperation::Cluster {
                cluster,
                name,
                routine,
                ..
            } => self.record_cluster_call(cluster, name, routine),
        }
    }

    // Report the count mismatch before analyzing any argument, so it takes precedence over
    // errors in arguments that cannot be matched to the signature.
    fn process_call_arguments(
        &mut self,
        name: impl fmt::Display,
        args: &[ast::SpannedExpression],
        formals: &[TypeSpec],
    ) -> Result<Vec<TypedExpression>, SemanticError> {
        check_argument_count(name, args.len(), formals.len())?;
        args.iter()
            .zip(formals)
            .map(|(arg, want)| self.process_expression_of_type(arg, want))
            .collect()
    }

    /// Find the operation that `owner$name` names. A cluster's operations are the routines its
    /// `is` list names; its other routines can't be named this way, even inside the cluster
    /// (CLU §13.3).
    fn resolve_type_operation(
        &self,
        owner: TypeSpec,
        name: &str,
        parameters: &[ast::Spanned<ast::Constant>],
    ) -> Result<TypeOperation<'lib>, SemanticError> {
        let cluster = match &owner {
            TypeSpec::Cluster(c) if c.actuals.is_empty() => c,
            _ if matches!(owner, TypeSpec::Cluster(_) | TypeSpec::Parameter(_))
                || builtins::requires_dispatch(&owner, name) =>
            {
                let value = Evaluator::new(self).operation(&owner, name, parameters)?;
                let TypeSpec::Procedure(signature) = value.typ() else {
                    return Err(SemanticError::IteratorCall(name.into()));
                };
                return Ok(TypeOperation::Indirect(
                    format!("{owner}${name}"),
                    Box::new(value.to_expression()),
                    signature,
                ));
            }
            _ => return resolve_operation(&owner, name, parameters).map(TypeOperation::Builtin),
        };
        let cluster = Arc::new(cluster.name.clone());
        let routine = self.cluster_operation(&cluster, name, parameters)?;
        Ok(TypeOperation::Cluster {
            cluster: cluster.clone(),
            name: name.to_owned(),
            routine,
            returns: procedure_returns(&cluster, name, routine)?,
        })
    }

    fn cluster_operation(
        &self,
        cluster: &str,
        name: &str,
        parameters: &[ast::Spanned<ast::Constant>],
    ) -> Result<&'lib ClusterRoutine, SemanticError> {
        let routine = self.exported_operation(cluster, name)?;
        self.require_instance(&format!("{cluster}${name}"))?;
        if !parameters.is_empty() {
            return Err(SemanticError::OperationTakesNoParameters {
                typ: cluster.to_string(),
                name: name.to_owned(),
            });
        }
        Ok(routine)
    }

    /// Resolve a type spec in the current scope.
    pub(super) fn process_typespec(&self, ast: &ast::TypeSpec) -> Result<TypeSpec, SemanticError> {
        Evaluator::new(self).typespec(ast)
    }

    pub(super) fn cur_cluster_name(&self) -> Option<&str> {
        self.cur_cluster
            .as_ref()
            .map(|cluster| cluster.name.as_str())
    }

    pub(super) fn defers_constants(&self) -> bool {
        self.signature_sources.is_some()
    }

    pub(super) fn deferred_type_error(&self, name: &str, key: &str) -> SemanticError {
        let names = self.deferred_names.borrow();
        let Some(target) = names.get(key) else {
            return SemanticError::NotAType(name.to_owned());
        };
        // A routine cannot be a type. Trying to resolve its signature here can create
        // a false dependency cycle when the routine belongs to the same module.
        if self.lib.resolve(&target.node).is_some()
            || self.signature_sources.is_some_and(|sources| {
                sources
                    .iter()
                    .flat_map(|(_, m)| &m.components)
                    .any(|item| item.node.name() == target.node)
            })
        {
            return SemanticError::NotAType(name.to_owned());
        }
        SemanticError::UndefinedSymbol(target.node.clone()).at(target.span)
    }

    /// The rep of the cluster being analyzed, if any.
    pub(super) fn cur_rep(&self) -> Option<&TypeSpec> {
        self.cur_cluster.as_ref().map(|cluster| &cluster.rep)
    }

    /// Resolve a name used as a type spec, including clusters in other modules.
    pub(super) fn named_type(&self, name: &str) -> Result<TypeSpec, SemanticError> {
        match self.lookup(name) {
            Some(Binding::Type(typ)) => {
                if matches!(typ, TypeSpec::Cluster(cluster) if cluster.name == name) {
                    self.require_instance(name)?;
                }
                Ok(typ.clone())
            }
            Some(Binding::Deferred(key)) => Err(self.deferred_type_error(name, key)),
            Some(_) => Err(SemanticError::NotAType(name.to_owned())),
            None if self.module_clusters.contains_key(name) || self.lib.cluster(name).is_some() => {
                self.require_instance(name)?;
                self.proc_external_refs.borrow_mut().insert(name.to_owned());
                Ok(TypeSpec::Cluster(Arc::new(name.to_owned().into())))
            }
            None => Err(SemanticError::UndefinedSymbol(name.to_owned())),
        }
    }

    /// Check that a value of type `got` can be assigned to a variable of type `want`, which must
    /// have the same type or be an `any` (CLU §9.1). Converting to `any` can run out of memory.
    ///
    /// Use this, or `include` for an expression, where the manual says one type is included in
    /// the other. Where it says they're equal, use `check_expression_type`.
    fn check_inclusion(&mut self, got: &TypeSpec, want: &TypeSpec) -> Result<(), SemanticError> {
        if *want != TypeSpec::Any {
            return check_expression_type(got, want);
        }
        if *got != TypeSpec::Any {
            self.raise_failure();
        }
        Ok(())
    }

    /// Convert `value` to the type `want` of the variable it's assigned to.
    fn include(
        &mut self,
        value: TypedExpression,
        want: &TypeSpec,
    ) -> Result<TypedExpression, SemanticError> {
        self.check_inclusion(&value.typ, want)?;
        Ok(if *want == TypeSpec::Any {
            value.into_any()
        } else {
            value
        })
    }

    /// Check each invocation result type against the type of the variable that receives it.
    fn check_result_types(
        &mut self,
        got: &[TypeSpec],
        want: &[TypeSpec],
    ) -> Result<(), SemanticError> {
        got.iter()
            .zip(want)
            .try_for_each(|(got, want)| self.check_inclusion(got, want))
    }

    /// Process an expression whose value is assigned to type `want`.
    fn process_expression_of_type(
        &mut self,
        ast: &ast::SpannedExpression,
        want: &TypeSpec,
    ) -> Result<TypedExpression, SemanticError> {
        let exp = self.process_expression(ast)?;
        self.include(exp, want).map_err(|error| error.at(ast.span))
    }

    fn process_declaration(&self, ast: &ast::Decl) -> Result<Decl, SemanticError> {
        Ok(Decl {
            names: ast.names.clone(),
            typ: self.process_typespec(&ast.typ)?,
            abstract_typ: None,
        })
    }
    fn apply_field_suffix(
        &mut self,
        target: TypedExpression,
        name: &str,
    ) -> Result<TypedExpression, SemanticError> {
        let op = match &target.typ {
            TypeSpec::Cluster(_) | TypeSpec::Parameter(_) => {
                self.resolve_type_operation(target.typ.clone(), &format!("get_{name}"), &[])?
            }
            typ => TypeOperation::Builtin(resolve_component_get(typ, name)?),
        };
        check_argument_count(&op, 1, op.args().len())?;
        let target = self.include(target, &op.args()[0])?;
        self.record_operation_call(&op);
        op.into_call(vec![target]).into_expression()
    }

    // Kept out of `process_expression_node` so `ResolvedOp` doesn't bloat its recursive stack frame.
    /// Apply a prefix operator, which its operand's type resolves.
    #[inline(never)]
    fn apply_unary_operator(
        &mut self,
        op: ast::UnaryOp,
        operand: TypedExpression,
        span: Option<SourceSpan>,
    ) -> Result<TypedExpression, SemanticError> {
        let resolved =
            self.resolve_type_operation(operand.typ.clone(), builtins::unary_operation(op), &[])?;
        check_argument_count(&resolved, 1, resolved.args().len())?;
        let operand = self
            .include(operand, &resolved.args()[0])
            .map_err(|error| error.at(span))?;
        let typ = single_result(&resolved, resolved.returns())?.clone();
        self.record_operation_call(&resolved);
        Ok(unary_expression(op, operand, typ, resolved.callee()))
    }

    /// Resolve an infix operator from its left operand's type, returning `(left, right_want,
    /// op_result, callee)`, where `left` is converted to the operation's first argument type and
    /// `callee` is the procedure that a cluster operation's call invokes.
    #[inline(never)]
    fn check_binary_left(
        &mut self,
        target: builtins::BinaryOpTarget,
        left: TypedExpression,
        span: Option<SourceSpan>,
    ) -> Result<(TypedExpression, TypeSpec, TypeSpec, Option<Primary>), SemanticError> {
        let resolved = self.resolve_type_operation(left.typ.clone(), target.name, &[])?;
        check_argument_count(&resolved, 2, resolved.args().len())?;
        let left = self
            .include(left, &resolved.args()[0])
            .map_err(|error| error.at(span))?;
        let result_typ = single_result(&resolved, resolved.returns())?.clone();
        self.record_operation_call(&resolved);
        let right_want = resolved.args()[1].clone();
        Ok((left, right_want, result_typ, resolved.callee()))
    }
}

/// Check the parts of a cluster's heading and body that its routines' signatures don't cover
/// (CLU §13.3): each name in the `is` list is distinct and names one of the cluster's routines,
/// and the routines have distinct names.
fn check_cluster_heading(cluster: &ast::Cluster) -> Result<(), SemanticError> {
    let mut routines = HashSet::new();
    for routine in &cluster.routines {
        let name = routine.node.name();
        if !routines.insert(name) {
            return Err(SemanticError::DuplicateSymbol(name.to_owned()).at(routine.span));
        }
    }
    let mut operations = HashSet::new();
    for op in &cluster.operations {
        if !operations.insert(op.node.as_str()) {
            return Err(SemanticError::DuplicateSymbol(op.node.clone()).at(op.span));
        }
        if !routines.contains(op.node.as_str()) {
            return Err(SemanticError::OperationNotDefined(op.node.clone()).at(op.span));
        }
    }
    Ok(())
}

fn resolve_signal_types<'a>(
    signals: &'a [ExceptionSpec],
    name: &str,
) -> Result<&'a [TypeSpec], SemanticError> {
    const FAILURE_TYPES: &[TypeSpec] = &[TypeSpec::String];
    if name == "failure" {
        return Ok(FAILURE_TYPES);
    }
    signals
        .iter()
        .find(|exception| exception.name == name)
        .map(|exception| exception.types.as_slice())
        .ok_or_else(|| SemanticError::UndeclaredSignal(name.to_owned()))
}

fn check_duplicate_handlers(
    handlers: &[ast::Spanned<ast::WhenHandler>],
) -> Result<(), SemanticError> {
    let mut seen = HashSet::new();
    for handler in handlers {
        for name in &handler.node.names {
            if !seen.insert(name.as_str()) {
                return Err(SemanticError::DuplicateHandler(name.clone()).at(handler.span));
            }
        }
    }
    Ok(())
}

fn check_handler_types(
    expected: &[TypeSpec],
    caught: &[(String, Vec<TypeSpec>)],
) -> Result<(), SemanticError> {
    for (name, types) in caught {
        if expected != types.as_slice() {
            return Err(SemanticError::HandlerTypeMismatch {
                name: name.clone(),
                expected: format_type_list(expected),
                got: format_type_list(types),
            });
        }
    }
    Ok(())
}

fn format_type_list<'a>(types: impl IntoIterator<Item = &'a TypeSpec>) -> String {
    types
        .into_iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A peeled postfix operation on an AST primary, processed iteratively so deep chains don't
/// overflow the stack.
enum PrimarySuffix<'a> {
    Call(&'a [ast::SpannedExpression]),
    Index(&'a ast::SpannedExpression),
    Field(&'a str),
}

#[derive(Clone, Copy, PartialEq)]
enum CallKind {
    Procedure,
    Iterator,
}

/// A resolved and argument-checked call, ready to be wrapped as an expression, statement, or
/// multiple assignment.
enum Call<'lib> {
    Indirect {
        signature: Arc<RoutineType>,
        target: Box<TypedExpression>,
        args: Vec<TypedExpression>,
    },
    Builtin {
        op: ResolvedOp,
        args: Vec<TypedExpression>,
    },
    Routine {
        name: String,
        args: Vec<TypedExpression>,
        results: &'lib [TypeSpec],
    },
}

impl Call<'_> {
    fn returns(&self) -> &[TypeSpec] {
        match self {
            Call::Builtin { op, .. } => op.returns(),
            Call::Indirect { signature, .. } => &signature.results,
            Call::Routine { results, .. } => results,
        }
    }

    fn into_expression(self) -> Result<TypedExpression, SemanticError> {
        match self {
            Call::Builtin { op, args } => typed_builtin_call(op, args),
            Call::Indirect {
                signature,
                target,
                args,
            } => {
                let label = match &target.exp {
                    Expression::Primary(
                        Primary::Identifier(name) | Primary::CheckedIdentifier(name),
                    ) => name.as_str(),
                    _ => "procedure value",
                };
                let typ = single_result(label, &signature.results)?.clone();
                Ok(TypedExpression {
                    typ,
                    exp: Expression::Primary(Primary::Invocation {
                        target: Box::new(Primary::Indirect(target)),
                        args,
                    }),
                })
            }
            Call::Routine {
                name,
                args,
                results,
            } => {
                let typ = single_result(&name, results)?.clone();
                Ok(invocation(Primary::Identifier(name), args, typ))
            }
        }
    }

    fn into_statement(self) -> Statement {
        match self {
            Call::Builtin { op, args } => Statement::BuiltinCall { op, args },
            Call::Indirect { target, args, .. } => Statement::Invocation {
                target: Primary::Indirect(target),
                args,
            },
            Call::Routine { name, args, .. } => Statement::Invocation {
                target: Primary::Identifier(name),
                args,
            },
        }
    }

    fn into_multi_assign(self, names: Vec<String>) -> Statement {
        match self {
            Call::Builtin { op, args } => Statement::MultiAssignBuiltinCall { names, op, args },
            Call::Indirect { target, args, .. } => Statement::MultiAssignInvocation {
                names,
                target: Primary::Indirect(target),
                args,
            },
            Call::Routine { name, args, .. } => Statement::MultiAssignInvocation {
                names,
                target: Primary::Identifier(name),
                args,
            },
        }
    }
}

/// What `T$name` names.
enum TypeOperation<'lib> {
    Builtin(ResolvedOp),
    Indirect(String, Box<TypedExpression>, Arc<RoutineType>),
    Cluster {
        cluster: Arc<String>,
        name: String,
        routine: &'lib ClusterRoutine,
        returns: &'lib [TypeSpec],
    },
}

impl<'lib> TypeOperation<'lib> {
    fn args(&self) -> &[TypeSpec] {
        match self {
            TypeOperation::Builtin(op) => op.args(),
            TypeOperation::Indirect(_, _, s) => &s.args,
            TypeOperation::Cluster { routine, .. } => &routine.signature.args,
        }
    }

    fn returns(&self) -> &[TypeSpec] {
        match self {
            TypeOperation::Builtin(op) => op.returns(),
            TypeOperation::Indirect(_, _, s) => &s.results,
            TypeOperation::Cluster { returns, .. } => returns,
        }
    }

    /// The procedure a call of a cluster operation invokes. Built-in operations have none.
    fn callee(&self) -> Option<Primary> {
        match self {
            TypeOperation::Builtin(_) => None,
            TypeOperation::Cluster { .. } => Some(Primary::Identifier(self.to_string())),
            TypeOperation::Indirect(_, target, _) => Some(Primary::Indirect(target.clone())),
        }
    }

    fn into_call(self, args: Vec<TypedExpression>) -> Call<'lib> {
        match self {
            TypeOperation::Builtin(op) => Call::Builtin { op, args },
            TypeOperation::Indirect(_, target, signature) => Call::Indirect {
                target,
                signature,
                args,
            },
            TypeOperation::Cluster {
                cluster,
                name,
                returns,
                ..
            } => Call::Routine {
                name: format!("{cluster}${name}"),
                args,
                results: returns,
            },
        }
    }
}

impl fmt::Display for TypeOperation<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TypeOperation::Builtin(op) => write!(f, "{op}"),
            TypeOperation::Indirect(name, ..) => f.write_str(name),
            TypeOperation::Cluster { cluster, name, .. } => write!(f, "{cluster}${name}"),
        }
    }
}

/// The results of a call to cluster routine `cluster$name`, which must be a procedure.
fn procedure_returns<'lib>(
    cluster: &str,
    name: &str,
    routine: &'lib ClusterRoutine,
) -> Result<&'lib [TypeSpec], SemanticError> {
    match &routine.signature.outputs {
        Outputs::Returns(returns) => Ok(returns),
        Outputs::Yields(_) => Err(SemanticError::IteratorCall(format!("{cluster}${name}"))),
    }
}

/// View `value`, of a `cvt` position's rep, as the cluster's type `outside` (CLU §13.3).
fn up_if_cvt(value: TypedExpression, outside: &TypeSpec, cvt: bool) -> TypedExpression {
    if !cvt {
        return value;
    }
    TypedExpression {
        typ: outside.clone(),
        exp: Expression::Up(Box::new(value)),
    }
}

/// Which way `up` or `down` converts between a cluster's type and its rep.
#[derive(Clone, Copy)]
enum Conversion {
    Up,
    Down,
}

impl Conversion {
    fn keyword(self) -> &'static str {
        match self {
            Conversion::Up => "up",
            Conversion::Down => "down",
        }
    }
}

/// A cluster being analyzed: the name of the type it defines, and its rep (CLU §13.3).
#[derive(Debug)]
struct CurrentCluster {
    typ: Arc<ClusterType>,
    name: Arc<String>,
    rep: TypeSpec,
}

/// Which of a routine's results, and which values of each of its exceptions, its heading
/// declares `cvt` (CLU §13.3).
#[derive(Debug, Default)]
struct CvtResults {
    /// The results of a procedure, or the values an iterator yields.
    outputs: Vec<bool>,
    signals: HashMap<String, Vec<bool>>,
}

/// What the routine being analyzed produces: a procedure's results, or the values each item of
/// an iterator holds.
#[derive(Debug, Clone, Copy)]
enum RoutineOutputs<'a> {
    Returns(&'a [TypeSpec]),
    Yields(&'a [TypeSpec]),
}

/// The parts of a procedure or iterator that heading resolution reads.
#[derive(Clone, Copy)]
struct RoutineSyntax<'a> {
    name: &'a str,
    parameters: &'a [ast::Parameter],
    restrictions: &'a [ast::Restriction],
    arg_list: &'a [ast::Decl],
    /// The returns clause of a procedure, or the yields clause of an iterator.
    outputs: &'a [ast::TypeSpec],
    signals: &'a [ast::ExceptionSpec],
    body: &'a ast::RoutineBody,
    iterator: bool,
}

impl<'a> From<&'a ast::Procedure> for RoutineSyntax<'a> {
    fn from(procedure: &'a ast::Procedure) -> Self {
        RoutineSyntax {
            name: &procedure.name,
            parameters: &procedure.parameters,
            restrictions: &procedure.restrictions,
            arg_list: &procedure.arg_list,
            outputs: &procedure.returns,
            signals: &procedure.signals,
            body: &procedure.body,
            iterator: false,
        }
    }
}

impl<'a> From<&'a ast::Iter> for RoutineSyntax<'a> {
    fn from(iterator: &'a ast::Iter) -> Self {
        RoutineSyntax {
            name: &iterator.name,
            parameters: &iterator.parameters,
            restrictions: &iterator.restrictions,
            arg_list: &iterator.arg_list,
            outputs: &iterator.yields,
            signals: &iterator.signals,
            body: &iterator.body,
            iterator: true,
        }
    }
}

impl<'a> From<&'a ast::Routine> for RoutineSyntax<'a> {
    fn from(routine: &'a ast::Routine) -> Self {
        match routine {
            ast::Routine::Procedure(procedure) => procedure.into(),
            ast::Routine::Iterator(iterator) => iterator.into(),
        }
    }
}

/// A routine's formal declarations, output types and exceptions, resolved in its scope. The
/// outputs and exceptions have the types the routine's callers see.
struct Heading {
    args: Vec<Decl>,
    outputs: Outputs,
    signals: Vec<ExceptionSpec>,
    cvt: CvtResults,
}

impl Heading {
    fn signature(self) -> Signature {
        Signature {
            args: self
                .args
                .iter()
                .flat_map(|decl| decl.names.iter().map(|_| decl.outside_typ().clone()))
                .collect(),
            outputs: self.outputs,
            signals: self.signals,
        }
    }
}

/// The resolved argument types, output types and exceptions of a procedure or iterator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub args: Vec<TypeSpec>,
    pub outputs: Outputs,
    pub signals: Vec<ExceptionSpec>,
}

impl Signature {
    pub(crate) fn routine_type(&self) -> RoutineType {
        RoutineType {
            args: self.args.clone(),
            results: match &self.outputs {
                Outputs::Returns(r) | Outputs::Yields(r) => r.clone(),
            },
            signals: self.signals.clone(),
        }
    }

    pub(crate) fn value_type(&self) -> TypeSpec {
        let signature = self.routine_type().into();
        match self.outputs {
            Outputs::Returns(_) => TypeSpec::Procedure(signature),
            Outputs::Yields(_) => TypeSpec::Iterator(signature),
        }
    }
}

/// What a routine passes to its caller when it doesn't signal: a procedure's results, or the
/// values in each item an iterator yields (CLU §13.1, §13.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outputs {
    Returns(Vec<TypeSpec>),
    Yields(Vec<TypeSpec>),
}

/// Find the built-in operation `name` of the resolved type `owner`.
pub(super) fn resolve_operation(
    owner: &TypeSpec,
    name: &str,
    parameters: &[ast::Spanned<ast::Constant>],
) -> Result<ResolvedOp, SemanticError> {
    resolve_builtin(owner, name, parameters, CallKind::Procedure)
}

fn resolve_builtin(
    owner: &TypeSpec,
    name: &str,
    parameters: &[ast::Spanned<ast::Constant>],
    kind: CallKind,
) -> Result<ResolvedOp, SemanticError> {
    let op = lookup_builtin(owner, name, parameters.len())?;
    match (kind, op.op().implementation) {
        (CallKind::Iterator, builtins::Implementation::Iterator(_)) => Ok(op),
        (CallKind::Iterator, _) => Err(SemanticError::NotAnIterator(op.to_string())),
        (CallKind::Procedure, builtins::Implementation::Iterator(_)) => {
            Err(SemanticError::IteratorCall(op.to_string()))
        }
        (CallKind::Procedure, _) => Ok(op),
    }
}

pub(super) fn lookup_builtin(
    owner: &TypeSpec,
    name: &str,
    parameter_count: usize,
) -> Result<ResolvedOp, SemanticError> {
    let op = builtins::lookup(owner, name).ok_or_else(|| SemanticError::UnknownOperation {
        typ: owner.to_string(),
        name: name.to_owned(),
    })?;
    if parameter_count != 0 {
        return Err(SemanticError::OperationTakesNoParameters {
            typ: owner.to_string(),
            name: name.to_owned(),
        });
    }
    Ok(op)
}

/// Resolve the `get_<name>` operation for a component selection `<primary>.<name>` (CLU §10.5.2).
///
/// Reports `UnknownField` for a `record` or `struct` missing selector `name`, and
/// `UnknownOperation` for any other type lacking a `get_<name>` operation.
pub(super) fn resolve_component_get(
    owner: &TypeSpec,
    name: &str,
) -> Result<ResolvedOp, SemanticError> {
    let op_name = format!("get_{name}");
    builtins::lookup(owner, &op_name).ok_or_else(|| match owner {
        TypeSpec::Record(_) | TypeSpec::Struct(_) => SemanticError::UnknownField {
            typ: owner.to_string(),
            name: name.to_owned(),
        },
        _ => SemanticError::UnknownOperation {
            typ: owner.to_string(),
            name: op_name,
        },
    })
}

/// Resolve the `set_<name>` operation for a component update `<primary>.<name> := <expression>`
/// (CLU §11.2.2).
///
/// Reports `UnknownField` for a `record` missing selector `name`, and `UnknownOperation` for any
/// other type (including immutable `struct`s) lacking a `set_<name>` operation.
fn resolve_component_set(owner: &TypeSpec, name: &str) -> Result<ResolvedOp, SemanticError> {
    let op_name = format!("set_{name}");
    builtins::lookup(owner, &op_name).ok_or_else(|| match owner {
        TypeSpec::Record(_) => SemanticError::UnknownField {
            typ: owner.to_string(),
            name: name.to_owned(),
        },
        _ => SemanticError::UnknownOperation {
            typ: owner.to_string(),
            name: op_name,
        },
    })
}

pub(super) fn single_result(
    name: impl fmt::Display,
    returns: &[TypeSpec],
) -> Result<&TypeSpec, SemanticError> {
    let [result] = returns else {
        return Err(SemanticError::CallNotSingleValued {
            name: name.to_string(),
            results: returns.len(),
        });
    };
    Ok(result)
}

/// A prefix operator applied to `operand`. A built-in operation stays an `Expression::UnaryExp` for
/// the desugar pass, and a cluster operation becomes a call of `callee`.
fn unary_expression(
    op: ast::UnaryOp,
    operand: TypedExpression,
    typ: TypeSpec,
    callee: Option<Primary>,
) -> TypedExpression {
    match callee {
        Some(callee) => invocation(callee, vec![operand], typ),
        None => TypedExpression {
            typ,
            exp: Expression::UnaryExp {
                op,
                exp: Box::new(operand),
            },
        },
    }
}

fn cluster_constant(cluster: &str, name: &str, routine: &ClusterRoutine) -> ConstValue {
    ConstValue::Routine {
        typ: routine.signature.value_type(),
        routine: RoutineName::Named(Callee::operation(cluster, name)),
    }
}

fn named_constant(
    routine: RoutineName,
    kind: CallKind,
    args: &[TypeSpec],
    results: &[TypeSpec],
    signals: &[ExceptionSpec],
) -> ConstValue {
    let signature = Arc::new(RoutineType {
        args: args.to_vec(),
        results: results.to_vec(),
        signals: signals.to_vec(),
    });
    ConstValue::Routine {
        typ: match kind {
            CallKind::Procedure => TypeSpec::Procedure(signature),
            CallKind::Iterator => TypeSpec::Iterator(signature),
        },
        routine,
    }
}

fn invocation(target: Primary, args: Vec<TypedExpression>, typ: TypeSpec) -> TypedExpression {
    TypedExpression {
        typ,
        exp: Expression::Primary(Primary::Invocation {
            target: Box::new(target),
            args,
        }),
    }
}

fn typed_builtin_call(
    op: ResolvedOp,
    args: Vec<TypedExpression>,
) -> Result<TypedExpression, SemanticError> {
    let typ = single_result(&op, op.returns())?.clone();
    Ok(TypedExpression {
        typ,
        exp: Expression::Primary(Primary::BuiltinCall { op, args }),
    })
}

pub(super) fn check_argument_count(
    name: impl fmt::Display,
    got: usize,
    expected: usize,
) -> Result<(), SemanticError> {
    if got != expected {
        return Err(SemanticError::ArgumentCountMismatch {
            name: name.to_string(),
            expected,
            got,
        });
    }
    Ok(())
}

/// A real literal must be zero or a normalized, finite value (Appendix II, section 4).
///
/// The lexer records whether the significand had any nonzero digit before rounding to `f64`, so a
/// literal such as `1e-400` that rounds all the way to `0.0` still reports underflow while actual
/// zero literals such as `0.0e-400` succeed. A literal whose exact value is just outside the range
/// but rounds to `Real_Max` or `Real_Min` is accepted.
pub(super) fn check_real_literal(r: CluReal) -> Result<f64, SemanticError> {
    if r.value.is_nan() {
        return Err(SemanticError::InvalidState);
    }
    if r.value.is_infinite() {
        return Err(SemanticError::RealLiteralOverflow);
    }
    if r.value.is_subnormal() || (r.nonzero_significand && r.value == 0.0) {
        return Err(SemanticError::RealLiteralUnderflow);
    }
    Ok(r.value)
}

/// The canonical field indices that each group of a record or struct constructor names, after
/// checking that the type is a record or struct and that every field is named exactly once.
pub(super) fn field_groups<'t>(
    typ: &'t TypeSpec,
    groups: &[ast::FieldInit],
) -> Result<(&'t Fields, Vec<Vec<usize>>), SemanticError> {
    let spec_fields = match typ {
        TypeSpec::Record(fields) | TypeSpec::Struct(fields) => fields,
        _ => {
            return Err(SemanticError::TypeMismatch(
                typ.to_string(),
                "record or struct".to_string(),
            ));
        }
    };
    let mut seen = vec![false; spec_fields.as_slice().len()];
    let mut group_indices = Vec::with_capacity(groups.len());
    for group in groups {
        if group.names.is_empty() {
            return Err(SemanticError::InvalidState);
        }
        let mut indices = Vec::with_capacity(group.names.len());
        for name in &group.names {
            let Some(index) = spec_fields.position(name) else {
                return Err(SemanticError::UnknownField {
                    typ: typ.to_string(),
                    name: name.clone(),
                });
            };
            if seen[index] {
                return Err(SemanticError::DuplicateField(name.clone()));
            }
            seen[index] = true;
            indices.push(index);
        }
        group_indices.push(indices);
    }
    if let Some((index, _)) = seen.iter().enumerate().find(|(_, &present)| !present) {
        return Err(SemanticError::MissingField {
            typ: typ.to_string(),
            name: spec_fields.as_slice()[index].name.clone(),
        });
    }
    Ok((spec_fields, group_indices))
}

pub(super) fn check_expression_type(got: &TypeSpec, want: &TypeSpec) -> Result<(), SemanticError> {
    if got != want {
        return Err(SemanticError::TypeMismatch(
            got.to_string(),
            want.to_string(),
        ));
    }
    Ok(())
}

fn check_assignment_count(targets: usize, values: usize) -> Result<(), SemanticError> {
    if targets != values {
        return Err(SemanticError::AssignmentCountMismatch {
            expected: targets,
            got: values,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::semantic::{error::SemanticError, library::Library, sem_tree::TypeSpec};
    use crate::testing::utils::parse_str;

    use super::{Analyzer, Binding};

    #[test]
    fn failed_analysis_restores_loop_depth_and_scopes() {
        let missing = SemanticError::UndefinedSymbol("missing".to_owned());
        let duplicate = SemanticError::DuplicateSymbol("local".to_owned());
        let assign_to_constant = SemanticError::AssignToConstant("limit".to_owned());
        let zero_divide =
            SemanticError::ConstantEvaluation("int$div signals zero_divide".to_owned());
        let cyclic = SemanticError::CyclicEquate("limit".to_owned());
        let duplicate_limit = SemanticError::DuplicateSymbol("limit".to_owned());
        let duplicate_handler = SemanticError::DuplicateHandler("e".to_owned());
        let exit_not_handled = SemanticError::ExitNotHandled("e".to_owned());
        let handler_mismatch = SemanticError::HandlerTypeMismatch {
            name: "zero_divide".to_owned(),
            expected: "Int".to_owned(),
            got: String::new(),
        };
        for (body, expected) in [
            ("while true do while true do missing := 1 end end", &missing),
            ("while true do if true then missing := 1 end end", &missing),
            (
                "while true do if false then else missing := 1 end end",
                &missing,
            ),
            ("begin begin missing := 1 end end", &missing),
            ("while true do begin missing := 1 end end", &missing),
            ("begin block_local: int := 0 missing := 1 end", &missing),
            ("begin first, local: int end", &duplicate),
            ("missing := 1", &missing),
            ("begin limit = 1 limit := 2 end", &assign_to_constant),
            ("while true do limit = 1 / 0 end", &zero_divide),
            ("if true then limit = 1 else limit = limit end", &cyclic),
            ("begin limit = 1 begin limit = 2 end end", &duplicate_limit),
            (
                "begin missing := 1 end except when e (hv: int): end",
                &missing,
            ),
            (
                "begin block_local: int := 0 end except when e (hv: int): missing := 1 end",
                &missing,
            ),
            (
                "begin end except when e (hv: int): limit = 1 / 0 end",
                &zero_divide,
            ),
            ("begin end except when e: when e: end", &duplicate_handler),
            (
                "begin x: int := 1 / 0 end except when zero_divide (hv: int): end",
                &handler_mismatch,
            ),
            ("begin missing := 1 end resignal failure", &missing),
            (
                "begin exit e(missing) end except when e (hv: int): end",
                &missing,
            ),
            ("begin exit e(1) end except others: end", &exit_not_handled),
        ] {
            let failed = parse_str(&format!(
                "start_up = proc(arg: int) local: int := 0 {body} end start_up"
            ));
            let valid = parse_str("start_up = proc(arg: int) local: int := 0 end start_up");
            let mut lib = Library::new();
            lib.process_module("test", &failed).unwrap();
            let mut analyzer = Analyzer::new("test", &lib);
            analyzer.insert_variable_binding("existing".to_owned(), TypeSpec::Bool);

            assert_eq!(&analyzer.analyze(&failed).unwrap_err(), expected);
            assert_eq!(analyzer.loop_depth, 0);
            assert!(analyzer.handler_frames.is_empty());
            assert_eq!(analyzer.scope_list.len(), 1);
            assert!(!analyzer.in_scope("arg"));
            assert!(!analyzer.in_scope("local"));
            assert!(!analyzer.in_scope("block_local"));
            assert!(!analyzer.in_scope("first"));
            assert!(!analyzer.in_scope("limit"));
            assert!(!analyzer.in_scope("hv"));
            assert_eq!(
                analyzer.lookup("existing"),
                Some(&Binding::Variable(TypeSpec::Bool))
            );

            for keyword in ["break", "continue"] {
                let outside =
                    parse_str(&format!("start_up = proc(arg: int) {keyword} end start_up"));
                assert_eq!(
                    analyzer.analyze(&outside).unwrap_err(),
                    SemanticError::OutsideLoop(keyword.to_owned())
                );
                assert_eq!(analyzer.scope_list.len(), 1);
                assert!(analyzer.handler_frames.is_empty());
            }
            analyzer.analyze(&valid).unwrap();
            analyzer.analyze(&valid).unwrap();
            assert_eq!(analyzer.scope_list.len(), 1);
            assert!(analyzer.handler_frames.is_empty());
        }
    }

    #[test]
    fn duplicate_formal_parameter_restores_scopes() {
        let valid = parse_str("start_up = proc(first: int, second: bool) end start_up");
        let mut lib = Library::new();
        lib.process_module("test", &valid).unwrap();
        let mut analyzer = Analyzer::new("test", &lib);
        analyzer.insert_variable_binding("existing".to_owned(), TypeSpec::Bool);

        for (params, duplicate) in [
            ("first, second, second: int", "second"),
            ("first: int, existing: bool", "existing"),
            ("start_up: int", "start_up"),
            ("first: int, START_UP: bool", "start_up"),
        ] {
            let failed = parse_str(&format!("start_up = proc({params}) end start_up"));
            assert_eq!(
                analyzer.analyze(&failed).unwrap_err(),
                SemanticError::DuplicateSymbol(duplicate.to_owned())
            );
            assert_eq!(analyzer.scope_list.len(), 1);
            assert!(analyzer.cur_outputs.is_none());
            assert!(!analyzer.in_scope("start_up"));
            assert!(!analyzer.in_scope("first"));
            assert!(!analyzer.in_scope("second"));
            assert_eq!(
                analyzer.lookup("existing"),
                Some(&Binding::Variable(TypeSpec::Bool))
            );
            analyzer.analyze(&valid).unwrap();
            assert_eq!(analyzer.scope_list.len(), 1);
            assert!(analyzer.cur_outputs.is_none());
        }
    }

    #[test]
    fn failed_analysis_resets_routine_name_uses() {
        let externals = parse_str("helper = proc() end helper");
        let call_then_bad_equate =
            parse_str("start_up = proc() helper() begin limit = 1 / 0 end end start_up");
        let local_then_missing =
            parse_str("start_up = proc() begin helper = 1 end missing := 1 end start_up");
        let local_helper = parse_str("start_up = proc() begin helper = 1 end end start_up");
        let calls_helper = parse_str("start_up = proc() helper() end start_up");
        let mut lib = Library::new();
        lib.process_module("external", &externals).unwrap();
        lib.process_module("test", &calls_helper).unwrap();
        let mut analyzer = Analyzer::new("test", &lib);

        for (failed, expected) in [
            (
                &call_then_bad_equate,
                SemanticError::ConstantEvaluation("int$div signals zero_divide".to_owned()),
            ),
            (
                &local_then_missing,
                SemanticError::UndefinedSymbol("missing".to_owned()),
            ),
        ] {
            assert_eq!(analyzer.analyze(failed).unwrap_err(), expected);
            assert!(analyzer.proc_external_refs.borrow().is_empty());
            assert!(analyzer.proc_local_names.is_empty());
            assert!(analyzer.invocations.borrow().is_empty());

            analyzer.analyze(&local_helper).unwrap();
            let analyzed = analyzer.analyze(&calls_helper).unwrap();
            let names: Vec<_> = analyzed
                .external_prototypes
                .iter()
                .map(|proto| proto.name.as_str())
                .collect();
            assert_eq!(names, ["helper"]);
        }
    }

    #[test]
    fn module_scope_is_restored_after_success_and_failure() {
        let helper = parse_str("helper = proc() end helper");
        let valid = parse_str(
            "limit = 10
             start_up = proc() local: int := limit helper() end start_up
             collision = proc() end collision",
        );
        let invalid_evaluation =
            parse_str("limit = 10 broken = 1 / 0 start_up = proc() end start_up");
        let invalid_collision = parse_str(
            "limit = 10 collision = 20
             start_up = proc() local: int := limit helper() collision() end start_up
             collision = proc() end collision",
        );
        let without_equates = parse_str("start_up = proc() local: int := limit end start_up");
        let mut lib = Library::new();
        lib.process_module("external", &helper).unwrap();
        lib.process_module("test", &valid).unwrap();
        let mut analyzer = Analyzer::new("test", &lib);
        analyzer.insert_variable_binding("existing".to_owned(), TypeSpec::Bool);
        let outer_scopes = analyzer.scope_list.clone();

        for (module, expected) in [
            (
                &invalid_evaluation,
                Err(SemanticError::ConstantEvaluation(
                    "int$div signals zero_divide".to_owned(),
                )),
            ),
            (
                &invalid_collision,
                Err(SemanticError::DuplicateSymbol("collision".to_owned())),
            ),
            (&valid, Ok(())),
            (
                &without_equates,
                Err(SemanticError::UndefinedSymbol("limit".to_owned())),
            ),
            (&valid, Ok(())),
        ] {
            assert_eq!(analyzer.analyze(module).map(|_| ()), expected);
            assert_eq!(analyzer.scope_list, outer_scopes);
            assert!(analyzer.proc_local_names.is_empty());
            assert!(analyzer.proc_external_refs.borrow().is_empty());
            assert!(analyzer.cur_outputs.is_none());
            assert!(analyzer.invocations.borrow().is_empty());
        }
    }

    #[test]
    fn module_equates_are_private_and_can_reuse_external_procedure_names() {
        let first = parse_str(
            "private_value = 7
             helper = proc() returns (int) return (private_value) end helper",
        );
        let second =
            parse_str("helper = 3 start_up = proc() returns (int) return (helper) end start_up");
        let reads_private =
            parse_str("start_up = proc() returns (int) return (private_value) end start_up");
        let calls_constant =
            parse_str("helper = 3 start_up = proc() returns (int) return (helper()) end start_up");
        let mut lib = Library::new();
        lib.process_module("first", &first).unwrap();
        lib.process_module("second", &second).unwrap();

        Analyzer::new("first", &lib).analyze(&first).unwrap();
        let mut analyzer = Analyzer::new("second", &lib);
        let analyzed = analyzer.analyze(&second).unwrap();
        assert!(analyzed.external_prototypes.is_empty());
        assert_eq!(
            analyzer.analyze(&reads_private).unwrap_err(),
            SemanticError::UndefinedSymbol("private_value".to_owned())
        );
        assert_eq!(
            analyzer.analyze(&calls_constant).unwrap_err(),
            SemanticError::NotCallable("helper".to_owned())
        );
    }

    #[test]
    fn module_equates_cannot_be_redeclared_or_assigned_via_other_statement_forms() {
        let pair = parse_str("pair = proc() returns (int, int) return (1, 2) end pair");
        let start_up = parse_str("start_up = proc() end start_up");
        let mut lib = Library::new();
        lib.process_module("external", &pair).unwrap();
        lib.process_module("test", &start_up).unwrap();
        let mut analyzer = Analyzer::new("test", &lib);

        let duplicate = SemanticError::DuplicateSymbol("limit".to_owned());
        let assign = SemanticError::AssignToConstant("limit".to_owned());
        for (statement, expected) in [
            ("limit: int := 11", &duplicate),
            ("fresh, limit: int := pair()", &duplicate),
            ("begin limit = 11 end", &duplicate),
            ("other, limit := 1, 2", &assign),
            ("other, limit := pair()", &assign),
        ] {
            let module = parse_str(&format!(
                "limit = 10 start_up = proc() other: int {statement} end start_up"
            ));
            assert_eq!(&analyzer.analyze(&module).unwrap_err(), expected);
        }
    }

    #[test]
    fn external_iterator_prototypes() {
        let externals = parse_str(
            "tick = iter () end tick
             pairs = iter (n: int) yields (string, int) signals (z, a(bool, string, int)) end pairs
             bag = cluster is elements
                 rep = int
                 elements = iter (b: cvt) yields (cvt, bool) signals (z, a(string, cvt))
                 end elements
             end bag",
        );
        let mut lib = Library::new();
        lib.process_module("external", &externals).unwrap();
        let mut analyzer = Analyzer::new("test", &lib);
        for (name, operation) in [("tick", None), ("pairs", None), ("bag", Some("elements"))] {
            analyzer.invocations.get_mut().insert(super::Callee {
                target: super::LinkTarget::Compiled,
                abstraction: name.to_owned(),
                operation: operation.map(str::to_owned),
            });
        }
        insta::assert_debug_snapshot!(analyzer.process_external_prototypes().unwrap());
    }

    #[test]
    fn folded_equates_keep_their_external_prototypes() {
        let externals = parse_str(
            "answer = proc () returns (int) return (1) end answer
             items = iter () yields (int) yield (1) end items
             unnamed = proc () end unnamed
             box = cluster is get, unnamed
                 rep = int
                 get = proc () returns (int) return (1) end get
                 unnamed = proc () end unnamed
             end box",
        );
        let module = parse_str(
            "alias = box$get
             same = alias = mine
             mine = proc () returns (int) return (2) end mine
             each = iter () yields (int) yield (2) end each
             start_up = proc ()
                 skipped = true cor answer = mine
                 begin equal = items = each end
             end start_up",
        );
        let mut lib = Library::new();
        lib.process_module("external", &externals).unwrap();
        lib.process_module("test", &module).unwrap();
        let analyzed = Analyzer::new("test", &lib).analyze(&module).unwrap();
        let names: Vec<_> = analyzed
            .external_prototypes
            .iter()
            .map(|prototype| prototype.name.as_str())
            .collect();
        assert_eq!(names, ["answer", "box$get", "items"]);
    }

    #[test]
    fn only_routine_values_refer_to_required_operations() {
        let externals = parse_str(
            "box = cluster is get, copy
                 rep = int
                 copy = proc (b: cvt) returns (cvt) return (b) end copy
                 get = proc () returns (int) return (1) end get
             end box",
        );
        let module = |body| {
            parse_str(&format!(
                "holder = cluster [t: type] is call where t has get: proctype () returns (int)
                     rep = null
                     call = proc () returns (int) return (t$get()) end call
                 end holder
                 mine = proc () returns (int) return (2) end mine
                 start_up = proc () {body} end start_up"
            ))
        };
        for (body, expected) in [
            ("h: holder[box]", None),
            ("same = array[box]$copy = array[box]$copy", Some("box$copy")),
            ("same = holder[box]$call = mine", Some("box$get")),
            ("return holder[box]$call()", Some("box$get")),
        ] {
            let module = module(body);
            let mut lib = Library::new();
            lib.process_module("external", &externals).unwrap();
            lib.process_module("test", &module).unwrap();
            let analyzed = Analyzer::new("test", &lib).analyze(&module).unwrap();
            let names = analyzed.external_prototypes.iter().map(|p| p.name.as_str());
            assert!(names.eq(expected), "{body}");
        }
    }

    #[test]
    fn external_prototypes_are_scoped_to_each_analysis() {
        let externals = parse_str(
            "value = proc() returns (int) return (1) end value
             accept = proc(i: int, b: bool) end accept",
        );
        let invalid = parse_str("start_up = proc() accept(value(), 2) end start_up");
        let with_call = parse_str("start_up = proc() accept(value(), true) end start_up");
        let valid = parse_str("start_up = proc() end start_up");
        let mut lib = Library::new();
        lib.process_module("external", &externals).unwrap();
        lib.process_module("test", &invalid).unwrap();

        let mut analyzer = Analyzer::new("test", &lib);
        assert_eq!(
            analyzer.analyze(&invalid).unwrap_err(),
            SemanticError::TypeMismatch("Int".to_owned(), "Bool".to_owned())
        );
        assert!(analyzer
            .analyze(&valid)
            .unwrap()
            .external_prototypes
            .is_empty());

        let analyzed = analyzer.analyze(&with_call).unwrap();
        let names: Vec<_> = analyzed
            .external_prototypes
            .iter()
            .map(|prototype| prototype.name.as_str())
            .collect();
        assert_eq!(names, ["accept", "value"]);
        assert!(analyzer
            .analyze(&valid)
            .unwrap()
            .external_prototypes
            .is_empty());
    }

    #[test]
    fn multi_assign_invocation_checks_result_count_before_targets() {
        let module = parse_str("start_up = proc() q: int q, missing := int$add(7, 2) end start_up");
        let mut lib = Library::new();
        lib.process_module("test", &module).unwrap();
        let mut analyzer = Analyzer::new("test", &lib);

        assert_eq!(
            analyzer.analyze(&module).unwrap_err(),
            SemanticError::AssignmentCountMismatch {
                expected: 2,
                got: 1,
            }
        );
    }

    #[test]
    fn a_long_call_chain_reports_the_first_non_procedure() {
        let src = format!(
            "run = proc (f: proctype () returns (int)) f{} end run",
            "()".repeat(1000)
        );
        let parsed = parse_str(&src);
        let mut lib = Library::new();
        lib.process_module("chain", &parsed).unwrap();
        let error = Analyzer::new("chain", &lib).analyze(&parsed).unwrap_err();
        assert!(error
            .to_string()
            .contains("cannot call a value of type Int"));
    }

    #[test]
    fn deep_field_chains_analyze_without_overflowing_the_stack() {
        use std::fmt::Write as _;

        // Valid 1,000-deep chain of nested records defined through chained type equates.
        let depth = 1_000;
        let mut valid_src = String::from("t0 = int\n");
        for i in 1..=depth {
            writeln!(&mut valid_src, "t{i} = record[a: t{}]", i - 1).unwrap();
        }
        write!(
            &mut valid_src,
            "start_up = proc(r: t{depth}) returns (int)\n    return (r"
        )
        .unwrap();
        for _ in 0..depth {
            valid_src.push_str(".a");
        }
        valid_src.push_str(")\nend start_up\n");

        let parsed = parse_str(&valid_src);
        let mut lib = Library::new();
        lib.process_module("deep_valid", &parsed).unwrap();
        Analyzer::new("deep_valid", &lib).analyze(&parsed).unwrap();

        // Valid 500-pair mixed `.a[1]` chain (interleaved 1-arg get_ and 2-arg fetch calls).
        let pairs = 500;
        let mut mixed_src = String::from("t0 = int\n");
        for i in 1..=pairs {
            writeln!(&mut mixed_src, "t{i} = record[a: array[t{}]]", i - 1).unwrap();
        }
        write!(
            &mut mixed_src,
            "start_up = proc(r: t{pairs}) returns (int)\n    return (r"
        )
        .unwrap();
        for _ in 0..pairs {
            mixed_src.push_str(".a[1 + 0]");
        }
        mixed_src.push_str(")\nend start_up\n");

        let parsed = parse_str(&mixed_src);
        let mut lib = Library::new();
        lib.process_module("deep_mixed", &parsed).unwrap();
        let analyzed = Analyzer::new("deep_mixed", &lib).analyze(&parsed).unwrap();
        // Derived Debug recurses once per nesting level, which analysis doesn't, so format the
        // tree on a stack big enough for it rather than the test thread's.
        let debug = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || format!("{analyzed:?}"))
            .unwrap()
            .join()
            .unwrap();
        assert!(!debug.contains("BinaryExp"));

        // Deep chain rooted at an int in a procedure body reports UnknownOperation without aborting.
        let mut proc_err_src = String::from("start_up = proc(n: int) returns (int)\n    return (n");
        for _ in 0..depth {
            proc_err_src.push_str(".a");
        }
        proc_err_src.push_str(")\nend start_up\n");
        let parsed = parse_str(&proc_err_src);
        let mut lib = Library::new();
        lib.process_module("deep_proc_err", &parsed).unwrap();
        assert_eq!(
            Analyzer::new("deep_proc_err", &lib)
                .analyze(&parsed)
                .unwrap_err(),
            SemanticError::UnknownOperation {
                typ: "Int".to_owned(),
                name: "get_a".to_owned(),
            }
        );

        // Deep chain rooted at an int equate reports UnknownOperation without aborting.
        let mut eq_err_src = String::from("start_up = proc()\n    n = 1\n    m = n");
        for _ in 0..depth {
            eq_err_src.push_str(".a");
        }
        eq_err_src.push_str("\nend start_up\n");
        let parsed = parse_str(&eq_err_src);
        let mut lib = Library::new();
        lib.process_module("deep_eq_err", &parsed).unwrap();
        assert_eq!(
            Analyzer::new("deep_eq_err", &lib)
                .analyze(&parsed)
                .unwrap_err(),
            SemanticError::UnknownOperation {
                typ: "Int".to_owned(),
                name: "get_a".to_owned(),
            }
        );

        // Skipped short-circuit branch checks field existence without evaluating division by zero,
        // while direct evaluation reports the division signal first.
        let skipped =
            parse_str("start_up = proc()\n    b = true cor int$div(1, 0).x\nend start_up");
        let mut lib = Library::new();
        lib.process_module("skipped", &skipped).unwrap();
        assert_eq!(
            Analyzer::new("skipped", &lib)
                .analyze(&skipped)
                .unwrap_err(),
            SemanticError::UnknownOperation {
                typ: "Int".to_owned(),
                name: "get_x".to_owned(),
            }
        );

        let direct = parse_str("start_up = proc()\n    b = int$div(1, 0).x\nend start_up");
        let mut lib = Library::new();
        lib.process_module("direct", &direct).unwrap();
        assert_eq!(
            Analyzer::new("direct", &lib).analyze(&direct).unwrap_err(),
            SemanticError::ConstantEvaluation("int$div signals zero_divide".to_owned())
        );
    }

    #[test]
    fn test_scoping() {
        let lib = Library::new();
        let mut a = Analyzer::new("test", &lib);

        a.with_scope(|a| {
            a.insert_variable_binding("one".to_owned(), TypeSpec::Int);
            a.with_scope(|a| {
                a.insert_variable_binding("two".to_owned(), TypeSpec::Bool);

                assert!(a.in_scope("one"));
                assert!(a.in_scope("two"));
                assert!(!a.in_scope("three"));

                assert_eq!(a.lookup("one"), Some(&Binding::Variable(TypeSpec::Int)));
                assert_eq!(a.lookup("two"), Some(&Binding::Variable(TypeSpec::Bool)));
                Ok(())
            })?;

            assert_eq!(a.lookup("one"), Some(&Binding::Variable(TypeSpec::Int)));
            assert_eq!(a.lookup("two"), None);
            Ok(())
        })
        .unwrap();

        assert_eq!(a.lookup("one"), None);
        assert_eq!(a.scope_list.len(), 1);
    }

    #[test]
    fn except_raise_sites() {
        let check = |src: &str, expected: Result<(), SemanticError>| {
            let parsed = parse_str(src);
            let mut lib = Library::new();
            lib.process_module("test", &parsed).unwrap();
            let got = Analyzer::new("test", &lib).analyze(&parsed).map(|_| ());
            assert_eq!(got, expected, "source:\n{src}");
        };

        let failure_mismatch = || {
            Err(SemanticError::HandlerTypeMismatch {
                name: "failure".to_owned(),
                expected: "Int".to_owned(),
                got: "String".to_owned(),
            })
        };
        let bounds_mismatch = || {
            Err(SemanticError::HandlerTypeMismatch {
                name: "bounds".to_owned(),
                expected: "Int".to_owned(),
                got: String::new(),
            })
        };

        // A mismatched failure handler is legal only if the read is definitely assigned.
        for body in [
            "while false do x := 1 end",
            "for x in int$from_to(2, 1) do end",
            "tagcase t tag a: x := 1 tag b: end",
        ] {
            check(
                &format!(
                    "p = proc(t: oneof[a, b: null]) x: int {body}
                          y: int := x except when failure (n: int): end end p"
                ),
                failure_mismatch(),
            );
        }
        check(
            "p = proc(t: oneof[a, b: null]) x: int
                tagcase t tag a: x := 1 tag b: x := 2 end
                y: int := x except when failure (n: int): end
             end p",
            Ok(()),
        );
        check(
            "p = proc() x: int
                begin x := 42 exit done end except when done:
                    y: int := x except when failure (n: int): end
                end
             end p",
            Ok(()),
        );
        check(
            "p = proc() begin x: int := 42 exit done end except when done:
                x: int
                y: int := x except when failure (n: int): end
             end end p",
            failure_mismatch(),
        );

        // Constructors raise `failure(string)`.
        check(
            "p = proc() a: array[int] := array[int]$[1] except when failure (n: int): end end p",
            failure_mismatch(),
        );
        check(
            "p = proc() s: sequence[int] := sequence[int]$[1] except when failure (n: int): end end p",
            failure_mismatch(),
        );
        check(
            "p = proc() r: record[x: int] := record[x: int]$ {x: 1} except when failure (n: int): end end p",
            failure_mismatch(),
        );
        check(
            "p = proc() r: struct[x: int] := struct[x: int]$ {x: 1} except when failure (n: int): end end p",
            failure_mismatch(),
        );

        // Non-sequence constants and bare `cand`/`cor` raise nothing.
        check(
            "c = 1 p = proc() x: int := c except when failure (n: int): end end p",
            Ok(()),
        );
        check(
            "p = proc() b: bool := true cand false except when failure (n: int): end end p",
            Ok(()),
        );
        check(
            "p = proc() b: bool := true cor false except when failure (n: int): end end p",
            Ok(()),
        );

        // Index fetch/store, field get/set, unary ops, and negated comparisons raise `failure`
        // (and their own signals).
        check(
            "p = proc(a: array[int]) x: int := a[1] except when bounds (z: int): end end p",
            bounds_mismatch(),
        );
        check(
            "p = proc(a: array[int]) x: int := a[1] except when failure (z: int): end end p",
            failure_mismatch(),
        );
        check(
            "p = proc(a: array[int]) a[1] := 2 except when bounds (z: int): end end p",
            bounds_mismatch(),
        );
        check(
            "p = proc(a: array[int]) a[1] := 2 except when failure (z: int): end end p",
            failure_mismatch(),
        );
        check(
            "p = proc(r: record[x: int]) y: int := r.x except when failure (z: int): end end p",
            failure_mismatch(),
        );
        check(
            "p = proc(r: record[x: int]) r.x := 1 except when failure (z: int): end end p",
            failure_mismatch(),
        );
        check(
            "p = proc(a: int) b: bool := a ~= 0 except when failure (z: int): end end p",
            failure_mismatch(),
        );
        check(
            "p = proc(b: bool) c: bool := ~b except when failure (z: int): end end p",
            failure_mismatch(),
        );
    }
}
