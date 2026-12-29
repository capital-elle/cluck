//! CLU library support for abstractions and their calling conventions.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::LazyLock;

use crate::parser::ast;

use super::analyzer::{Analyzer, Binding, Outputs, Signature, Signatures};
use super::error::SemanticError;
use super::sem_tree::{ExceptionSpec, LinkTarget, Parameter, TypeSpec};

/// The calling convention used by an abstraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Convention {
    /// The native CLU calling convention.
    Native,
    /// The foreign function interface calling convention.
    FFI,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Abstraction {
    /// A top-level procedure or iterator.
    Routine {
        name: String,
        /// The signals are sorted by name.
        signature: Signature,
        convention: Convention,
    },
    /// A cluster (CLU §13.3), with every routine it defines.
    Cluster {
        name: String,
        routines: BTreeMap<String, ClusterRoutine>,
    },
}

impl Abstraction {
    fn native(
        name: &str,
        args: Vec<TypeSpec>,
        outputs: Outputs,
        mut signals: Vec<ExceptionSpec>,
    ) -> Self {
        // Declared signals get status numbers in name order (cluck_internals/exceptions.md), so
        // the order in the signals clause, which doesn't matter in CLU (§7.14), is dropped here.
        signals.sort_by(|a, b| a.name.cmp(&b.name));
        Abstraction::Routine {
            name: name.to_owned(),
            signature: Signature {
                args,
                outputs,
                signals,
            },
            convention: Convention::Native,
        }
    }
}

/// One routine of a cluster. Only the routines the cluster's `is` list names are operations of
/// its type; the others can only be called inside the cluster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterRoutine {
    /// The signals are sorted by name.
    pub signature: Signature,
    pub exported: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LibraryError {
    /// The name is bound, but not to the kind of abstraction the caller expected.
    WrongAbstraction(String),
    /// No abstraction is bound to this name.
    NotFound(String),
    DuplicateName(String),
    /// An equate file was added after a procedure, whose signature might have resolved a name
    /// differently without it.
    EquatesAfterProcedures,
    /// The module's equates or a procedure's signature failed semantic analysis, such as a
    /// signature naming an unknown type.
    Semantic(SemanticError),
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibraryError::WrongAbstraction(name) => {
                write!(f, "'{name}' is not the kind of abstraction expected here")
            }
            LibraryError::NotFound(name) => write!(f, "no abstraction named '{name}'"),
            LibraryError::DuplicateName(name) => {
                write!(f, "duplicate abstraction name '{name}'")
            }
            LibraryError::EquatesAfterProcedures => {
                write!(f, "equate files must be added before any procedure")
            }
            LibraryError::Semantic(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for LibraryError {}

/// The compilation environment (CLU §4): the procedures of every module, and the equates of
/// every equate file, that a module can refer to by name.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Library {
    lib: HashMap<String, Abstraction>,
    definitions: HashMap<String, String>,
    /// Only generators have entries. A forward-declared cluster has an empty list until its signature is resolved.
    generators: BTreeMap<String, Vec<Parameter>>,
    pub(super) requirements: BTreeMap<String, Vec<super::requirements::Requirement>>,
    equates: HashMap<String, Binding>,
    /// Hide shadowable runtime procedures before registering the modules that replace them.
    hidden_runtime: BTreeSet<&'static str>,
}

#[derive(PartialEq)]
enum ShadowPolicy {
    /// Top-level definitions and equate files cannot reuse this name. Module-local equates can.
    Reserved,
    /// Top-level definitions and equate files may replace this procedure.
    Shadowable,
}

struct RuntimeProcedure {
    abstraction: Abstraction,
    symbol: &'static str,
    policy: ShadowPolicy,
}

// Runtime procedures have no source module and do not close registration of equate files.
static RUNTIME_PROCS: LazyLock<HashMap<&str, RuntimeProcedure>> = LazyLock::new(|| {
    use ShadowPolicy::{Reserved, Shadowable};
    use TypeSpec::{Date, FileName, Int, Real, String};

    let mut procs = HashMap::new();
    // The last three arguments follow a CLU heading (arguments, returns, signals).
    let mut register = |name: &'static str, symbol, policy, args, returns, signals| {
        let abstraction = Abstraction::native(name, args, Outputs::Returns(returns), signals);
        procs.insert(
            name,
            RuntimeProcedure {
                abstraction,
                symbol,
                policy,
            },
        );
    };
    let not_possible = || ExceptionSpec {
        name: "not_possible".into(),
        types: vec![String],
    };

    for &(name, symbol) in super::builtins::CLOCKS {
        register(name, symbol, Shadowable, vec![], vec![Date], vec![]);
    }
    register(
        "working_dir",
        "CLU_RT_working_dir",
        Reserved,
        vec![],
        vec![String],
        vec![],
    );
    register(
        "set_working_dir",
        "CLU_RT_set_working_dir",
        Reserved,
        vec![String],
        vec![],
        vec![
            ExceptionSpec {
                name: "bad_format".into(),
                types: vec![],
            },
            not_possible(),
        ],
    );
    register(
        "delete_file",
        "CLU_RT_delete_file",
        Reserved,
        vec![FileName],
        vec![],
        vec![not_possible()],
    );
    register(
        "rename_file",
        "CLU_RT_rename_file",
        Reserved,
        vec![FileName, FileName], // source, destination
        vec![],
        vec![not_possible()],
    );
    register(
        "user_name",
        "CLU_RT_user_name",
        Reserved,
        vec![],
        vec![String],
        vec![],
    );

    let illegal_width = || ExceptionSpec {
        name: "illegal_field_width".into(),
        types: vec![],
    };
    register(
        "e_form",
        "CLU_RT_e_form",
        Reserved,
        vec![Real, Int, Int], // value, whole digits, fractional digits
        vec![String],
        vec![illegal_width()],
    );
    for (name, symbol) in [("f_form", "CLU_RT_f_form"), ("g_form", "CLU_RT_g_form")] {
        register(
            name,
            symbol,
            Reserved,
            vec![Real, Int, Int], // value, whole digits, fractional digits
            vec![String],
            vec![
                illegal_width(),
                ExceptionSpec {
                    name: "insufficient_field_width".into(),
                    types: vec![],
                },
            ],
        );
    }
    procs
});

pub(super) type Sources<'a> = &'a [(Cow<'a, str>, &'a ast::Module)];

fn dependency(e: &SemanticError) -> Option<&str> {
    match e.cause() {
        SemanticError::UndefinedSymbol(name) => Some(name),
        SemanticError::UnknownOperation { typ, .. } => Some(typ),
        _ => None,
    }
}

impl Library {
    /// Create a new empty library.
    pub fn new() -> Library {
        Library::default()
    }

    /// Register a native proc and its defining module together, so every abstraction in `lib`
    /// is guaranteed to have a matching entry in `definitions` — callers (e.g.
    /// `get_definition_module`) can rely on that invariant instead of handling a missing module.
    /// `signals` must already be checked: distinct names, and none of them `failure` (§13.1).
    /// `process_module` checks them while it resolves the signatures.
    pub fn add_native_proc(
        &mut self,
        name: &str,
        mod_name: &str,
        args: Vec<TypeSpec>,
        returns: Vec<TypeSpec>,
        signals: Vec<ExceptionSpec>,
    ) -> Result<(), LibraryError> {
        self.add_native_routine(name, mod_name, args, Outputs::Returns(returns), signals)
    }

    /// Register a native procedure or iterator, as `add_native_proc` describes.
    fn add_native_routine(
        &mut self,
        name: &str,
        mod_name: &str,
        args: Vec<TypeSpec>,
        outputs: Outputs,
        signals: Vec<ExceptionSpec>,
    ) -> Result<(), LibraryError> {
        if self.lib.contains_key(name) || self.reserved_or_equated(name) {
            return Err(LibraryError::DuplicateName(name.to_owned()));
        }
        let abstraction = Abstraction::native(name, args, outputs, signals);
        self.lib.insert(name.to_owned(), abstraction);
        self.definitions
            .insert(name.to_owned(), mod_name.to_owned());
        Ok(())
    }

    /// An equate or a signature can name a procedure before its module is
    /// registered. Hide shadowed procedures up front so normal dependency resolution wins.
    pub fn for_modules<'a>(modules: impl IntoIterator<Item = &'a ast::Module>) -> Self {
        let mut lib = Self::new();
        for module in modules {
            lib.hide_shadowed_procedures(module);
        }
        lib
    }

    fn hide_shadowed_procedures(&mut self, module: &ast::Module) {
        for item in &module.components {
            if let Some((&name, procedure)) = RUNTIME_PROCS.get_key_value(item.node.name())
                && procedure.policy == ShadowPolicy::Shadowable
            {
                self.hidden_runtime.insert(name);
            }
        }
    }

    /// Look up a previously selected target, even if a later equate has hidden its name.
    pub(super) fn definition(&self, name: &str, target: LinkTarget) -> Option<&Abstraction> {
        match target {
            LinkTarget::Compiled => self.lib.get(name),
            LinkTarget::Runtime(_) => Some(&RUNTIME_PROCS.get(name)?.abstraction),
        }
    }

    /// Choose the definition and link target currently visible under this library name.
    pub(super) fn resolve(&self, name: &str) -> Option<(&Abstraction, LinkTarget)> {
        if let Some(definition) = self.lib.get(name) {
            return Some((definition, LinkTarget::Compiled));
        }
        if self.hidden_runtime.contains(name) || self.equates.contains_key(name) {
            return None;
        }
        let procedure = RUNTIME_PROCS.get(name)?;
        Some((
            &procedure.abstraction,
            LinkTarget::Runtime(procedure.symbol),
        ))
    }

    fn reserved_or_equated(&self, name: &str) -> bool {
        self.equate(name).is_some()
            || RUNTIME_PROCS
                .get(name)
                .is_some_and(|p| p.policy == ShadowPolicy::Reserved)
    }

    /// Look up a proc by name.
    pub fn get_proc(&self, name: &str) -> Result<&Abstraction, LibraryError> {
        match self.resolve(name).map(|(abstraction, _)| abstraction) {
            Some(
                proc @ Abstraction::Routine {
                    signature:
                        Signature {
                            outputs: Outputs::Returns(_),
                            ..
                        },
                    ..
                },
            ) => Ok(proc),
            Some(_) => Err(LibraryError::WrongAbstraction(name.to_owned())),
            None => Err(LibraryError::NotFound(name.to_owned())),
        }
    }

    /// Look up an iterator by name.
    pub fn get_iter(&self, name: &str) -> Result<&Abstraction, LibraryError> {
        match self.resolve(name).map(|(abstraction, _)| abstraction) {
            Some(
                iter @ Abstraction::Routine {
                    signature:
                        Signature {
                            outputs: Outputs::Yields(_),
                            ..
                        },
                    ..
                },
            ) => Ok(iter),
            Some(_) => Err(LibraryError::WrongAbstraction(name.to_owned())),
            None => Err(LibraryError::NotFound(name.to_owned())),
        }
    }

    /// Look up the routines of a cluster by the cluster's name.
    pub(super) fn cluster(&self, name: &str) -> Option<&BTreeMap<String, ClusterRoutine>> {
        match self.lib.get(name) {
            Some(Abstraction::Cluster { routines, .. }) => Some(routines),
            _ => None,
        }
    }

    pub fn parameters(&self, name: &str) -> Option<&[Parameter]> {
        self.generators.get(name).map(Vec::as_slice)
    }

    /// Retrieve the name of the module that defines the given abstraction.
    pub fn get_definition_module(&self, abs_name: &str) -> Option<&str> {
        self.definitions.get(abs_name).map(String::as_str)
    }

    /// Top-level definitions and equate files can't reuse these names. CLU §13 permits purely
    /// local definitions, so module equates and routine-local names can.
    pub(super) fn builtin_type(name: &str) -> Option<&'static Binding> {
        match name {
            "date" => Some(&Binding::Type(TypeSpec::Date)),
            "file_name" => Some(&Binding::Type(TypeSpec::FileName)),
            "istream" => Some(&Binding::Type(TypeSpec::Istream)),
            "stream" => Some(&Binding::Type(TypeSpec::Stream)),
            _ => None,
        }
    }

    /// Look up a built-in type or a constant or type bound by an equate file.
    pub(super) fn equate(&self, name: &str) -> Option<&Binding> {
        self.equates.get(name).or_else(|| Self::builtin_type(name))
    }

    /// Add the equates of an equate file. They may refer to each other and to the equates of
    /// files added before them. All of the equates are added, or none are. Equate files must be
    /// added before any procedure.
    pub fn process_equate_file(
        &mut self,
        equates: &[ast::SpannedEquate],
    ) -> Result<(), LibraryError> {
        if !self.lib.is_empty() {
            return Err(LibraryError::EquatesAfterProcedures);
        }
        for equate in equates {
            let name = &equate.node.name;
            if self.reserved_or_equated(name) {
                return Err(LibraryError::Semantic(
                    SemanticError::DuplicateSymbol(name.clone()).at(equate.span),
                ));
            }
        }
        let bindings = Analyzer::resolve_equates(equates, self).map_err(LibraryError::Semantic)?;
        self.equates.extend(bindings);
        Ok(())
    }

    /// Add the name of each cluster a module defines, so that a signature in any module can name
    /// the cluster's type whatever order the modules are processed in. `process_module` adds the
    /// cluster's routines later. All of the names are added, or none are. A name stays declared
    /// even if `process_module` then fails for its module, since other modules may already have
    /// resolved signatures that name it.
    pub fn declare_clusters(
        &mut self,
        mod_name: &str,
        module: &ast::Module,
    ) -> Result<(), LibraryError> {
        let clusters: Vec<_> = module
            .components
            .iter()
            .filter_map(|item| match &item.node {
                ast::TopLevelItem::Cluster(cluster) => Some(cluster),
                ast::TopLevelItem::Procedure(_) | ast::TopLevelItem::Iterator(_) => None,
            })
            .collect();
        let mut names = HashSet::new();
        for cluster in &clusters {
            let name = cluster.name.as_str();
            if self.lib.contains_key(name) || self.reserved_or_equated(name) || !names.insert(name)
            {
                return Err(LibraryError::DuplicateName(name.to_owned()));
            }
        }
        for cluster in clusters {
            let name = &cluster.name;
            if !cluster.parameters.is_empty() {
                self.generators.insert(name.clone(), vec![]);
            }
            self.lib.insert(
                name.to_owned(),
                Abstraction::Cluster {
                    name: name.to_owned(),
                    routines: BTreeMap::new(),
                },
            );
            self.definitions
                .insert(name.to_owned(), mod_name.to_owned());
        }
        Ok(())
    }

    /// Register the procedures and clusters of a parsed module into the library.
    pub fn process_module(
        &mut self,
        mod_name: &str,
        module: &ast::Module,
    ) -> Result<(), LibraryError> {
        let previous = self.hidden_runtime.clone();
        self.hide_shadowed_procedures(module);
        let result = self.register(mod_name, module, &[(Cow::Borrowed(mod_name), module)]);
        self.hidden_runtime = previous;
        result
    }

    pub(crate) fn register(
        &mut self,
        mod_name: &str,
        module: &ast::Module,
        sources: Sources<'_>,
    ) -> Result<(), LibraryError> {
        let resolved = match Analyzer::resolve_signatures(module, self, Some(sources)) {
            Err(e) if dependency(&e).is_some() => self.resolve_dependencies(module, sources, e)?,
            result => result.map_err(LibraryError::Semantic)?,
        };
        self.install(mod_name, module, resolved)
    }

    // Only a constant in a signature can need another routine during registration.
    // Resolve those dependencies in a scratch library so a failed registration is atomic.
    fn resolve_dependencies(
        &self,
        module: &ast::Module,
        sources: Sources<'_>,
        mut error: SemanticError,
    ) -> Result<Signatures, LibraryError> {
        let mut scratch = self.clone();
        for (source, ast) in sources {
            if ast.components.iter().any(|item| {
                matches!(&item.node, ast::TopLevelItem::Cluster(c) if scratch.cluster(&c.name).is_none())
            }) {
                scratch.declare_clusters(source, ast)?;
            }
        }
        let mut stack: Vec<(&str, &str, ast::Module)> = vec![];
        loop {
            let Some(name) = dependency(&error) else {
                return Err(LibraryError::Semantic(error));
            };
            let Some((source, ast, index, item)) = sources.iter().find_map(|(source, ast)| {
                ast.components
                    .iter()
                    .enumerate()
                    .find(|(_, item)| item.node.name() == name)
                    .map(|(index, item)| (source, ast, index, item))
            }) else {
                return Err(LibraryError::Semantic(error));
            };
            let key = item.node.name();
            if let Some(i) = stack.iter().position(|(active, ..)| *active == key) {
                let path = stack[i..]
                    .iter()
                    .map(|(n, ..)| *n)
                    .chain([key])
                    .collect::<Vec<_>>()
                    .join(" -> ");
                return Err(LibraryError::Semantic(
                    SemanticError::InvalidActuals(format!("cyclic signature dependency: {path}"))
                        .at(item.span),
                ));
            }
            if scratch.lib.get(name).is_some_and(
                |a| !matches!(a, Abstraction::Cluster { routines, .. } if routines.is_empty()),
            ) {
                return Err(LibraryError::Semantic(error));
            }
            stack.push((
                key,
                source,
                ast::Module {
                    equates: ast
                        .equates
                        .iter()
                        .filter(|group| group.before <= index)
                        .map(|group| ast::EquateGroup {
                            before: 0,
                            equates: group.equates.clone(),
                        })
                        .collect(),
                    components: vec![item.clone()],
                },
            ));
            loop {
                let ast = stack.last().map_or(module, |(_, _, ast)| ast);
                match Analyzer::resolve_signatures(ast, &scratch, Some(sources)) {
                    Err(e) => {
                        error = e;
                        break;
                    }
                    Ok(sigs) => match stack.pop() {
                        None => return Ok(sigs),
                        Some((_, source, ast)) => scratch.install(source, &ast, sigs)?,
                    },
                }
            }
        }
    }

    fn install(
        &mut self,
        mod_name: &str,
        module: &ast::Module,
        mut resolved: Signatures,
    ) -> Result<(), LibraryError> {
        // Validate every name before mutating `self`, preserving the all-or-nothing guarantee
        // without cloning the library.
        let mut names = HashSet::new();
        for item in &module.components {
            let (name, declared_here) = match &item.node {
                ast::TopLevelItem::Procedure(procedure) => (&procedure.name, false),
                ast::TopLevelItem::Iterator(iterator) => (&iterator.name, false),
                ast::TopLevelItem::Cluster(cluster) => {
                    (&cluster.name, self.declared_cluster(cluster, mod_name))
                }
            };
            if (self.lib.contains_key(name) && !declared_here)
                || self.reserved_or_equated(name)
                || !names.insert(name.as_str())
            {
                return Err(LibraryError::DuplicateName(name.clone()));
            }
        }

        // A specification can rename parameters and list restrictions in any order.
        // Assign slots before substitution, when op[n] and op[1] are still distinct.
        for (name, requirements) in &mut resolved.requirements {
            let parent = name
                .split_once('$')
                .and_then(|(c, _)| resolved.generators.get(c));
            let params: Vec<_> = parent
                .into_iter()
                .chain(resolved.generators.get(name))
                .flatten()
                .collect();
            let mut ordered = BTreeMap::new();
            for r in requirements.drain(..) {
                let position = params.iter().position(|p| p.id() == &r.formal);
                let actuals: Vec<_> = r
                    .actuals
                    .iter()
                    .map(|a| super::fingerprint::actual_key(a, &params))
                    .collect();
                // Identical declarations were merged by add_requirement. Never let
                // a fingerprint collision make the source order decide the layout.
                if ordered
                    .insert((position, r.name.clone(), actuals), r)
                    .is_some()
                {
                    return Err(LibraryError::Semantic(SemanticError::InvalidActuals(
                        format!("ambiguous operation fingerprints in '{name}'"),
                    )));
                }
            }
            requirements.extend(ordered.into_values());
        }

        let mut signatures = resolved.routines.into_iter();
        let mut next_signature = || {
            signatures
                .next()
                .ok_or(LibraryError::Semantic(SemanticError::InvalidState))
        };
        let mut top_level = vec![];
        let mut clusters = vec![];
        for item in &module.components {
            match &item.node {
                ast::TopLevelItem::Procedure(procedure) => {
                    top_level.push((&procedure.name, next_signature()?));
                }
                ast::TopLevelItem::Iterator(iterator) => {
                    top_level.push((&iterator.name, next_signature()?));
                }
                ast::TopLevelItem::Cluster(cluster) => {
                    let mut routines = BTreeMap::new();
                    for routine in &cluster.routines {
                        let mut signature = next_signature()?;
                        signature.signals.sort_by(|a, b| a.name.cmp(&b.name));
                        let name = routine.node.name();
                        let exported = cluster.operations.iter().any(|op| op.node == name);
                        routines.insert(
                            name.to_owned(),
                            ClusterRoutine {
                                signature,
                                exported,
                            },
                        );
                    }
                    clusters.push((&cluster.name, routines));
                }
            }
        }

        for (name, signature) in top_level {
            self.add_native_routine(
                name,
                mod_name,
                signature.args,
                signature.outputs,
                signature.signals,
            )?;
        }
        self.generators.extend(resolved.generators);
        self.requirements.extend(resolved.requirements);
        for (name, routines) in clusters {
            self.lib.insert(
                name.clone(),
                Abstraction::Cluster {
                    name: name.clone(),
                    routines,
                },
            );
            self.definitions.insert(name.clone(), mod_name.to_owned());
        }
        Ok(())
    }

    /// Evaluate the constant equates of a module that `process_module` registered, which it
    /// defers. A spec file is never analyzed, so this is the only check of its constants.
    pub fn check_constant_equates(&self, module: &ast::Module) -> Result<(), LibraryError> {
        Analyzer::resolve_signatures(module, self, None)
            .map(|_| ())
            .map_err(LibraryError::Semantic)
    }

    /// Other signatures may already depend on whether this name requires parameters.
    fn declared_cluster(&self, cluster: &ast::Cluster, mod_name: &str) -> bool {
        let name = &cluster.name;
        self.parameters(name).is_none() == cluster.parameters.is_empty()
            && self
                .definitions
                .get(name)
                .is_some_and(|module| module == mod_name)
            && matches!(
                self.lib.get(name),
                Some(Abstraction::Cluster { routines, .. }) if routines.is_empty()
            )
    }

    /// Return a deterministic string representation of the library, for snapshot testing.
    pub fn stable_string(&self) -> String {
        let mut sorted_lib: Vec<_> = self.lib.iter().collect();
        sorted_lib.sort_by(|a, b| a.0.cmp(b.0));

        let mut sorted_def: Vec<_> = self.definitions.iter().collect();
        sorted_def.sort_by(|a, b| a.0.cmp(b.0));

        let mut result = format!("lib: {:#?}\n definitions: {:#?}", sorted_lib, sorted_def);
        if !self.generators.is_empty() {
            result.push_str(&format!("\n parameters: {:#?}", self.generators));
        }
        if !self.requirements.is_empty() {
            result.push_str(&format!("\n requirements: {:#?}", self.requirements));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ast::{self, Decl, Module, Procedure, RoutineBody, Spanned, TopLevelItem};

    fn procedure(name: &str, arg_list: Vec<Decl>) -> Spanned<TopLevelItem> {
        Spanned::new(
            TopLevelItem::Procedure(Procedure {
                parameters: Vec::new(),
                restrictions: Vec::new(),
                name: name.to_owned(),
                arg_list,
                returns: Vec::new(),
                signals: Vec::new(),
                body: RoutineBody {
                    equates: Vec::new(),
                    own_vars: Vec::new(),
                    statements: Vec::new(),
                },
            }),
            None,
        )
    }

    #[test]
    fn existing_name_leaves_library_unchanged() {
        let mut library = Library::new();
        library
            .add_native_proc(
                "existing",
                "original",
                vec![TypeSpec::Bool],
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        let before = library.clone();
        let module = Module {
            equates: Vec::new(),
            components: vec![
                procedure("new", Vec::new()),
                procedure("existing", Vec::new()),
            ],
        };

        assert_eq!(
            library.process_module("module", &module),
            Err(LibraryError::DuplicateName("existing".to_owned()))
        );
        assert_eq!(library, before);
    }

    #[test]
    fn duplicate_module_name_inserts_neither_procedure() {
        let mut library = Library::new();
        let before = library.clone();
        let module = Module {
            equates: Vec::new(),
            components: vec![
                procedure("duplicate", Vec::new()),
                procedure("duplicate", Vec::new()),
            ],
        };

        assert_eq!(
            library.process_module("module", &module),
            Err(LibraryError::Semantic(SemanticError::DuplicateSymbol(
                "duplicate".to_owned()
            )))
        );
        assert_eq!(library, before);
        assert_eq!(
            library.get_proc("duplicate"),
            Err(LibraryError::NotFound("duplicate".to_owned()))
        );
    }

    #[test]
    fn unresolved_signature_type_inserts_no_procedure() {
        let mut library = Library::new();
        let before = library.clone();
        let mut broken = procedure("broken", Vec::new());
        let TopLevelItem::Procedure(proc) = &mut broken.node else {
            panic!("expected a procedure");
        };
        proc.returns = vec![ast::TypeSpec::Named("nosuch".to_owned())];
        let module = Module {
            equates: Vec::new(),
            components: vec![procedure("fine", Vec::new()), broken],
        };

        assert_eq!(
            library.process_module("module", &module),
            Err(LibraryError::Semantic(SemanticError::UndefinedSymbol(
                "nosuch".to_owned()
            )))
        );
        assert_eq!(library, before);
    }

    #[test]
    fn registering_checks_the_module_scope_without_analysis() {
        // A spec file is only registered, never analyzed, so registering must reject this itself.
        let module = crate::testing::utils::parse_str(
            "helper = int\nhelper = proc(x: helper)\nend helper\n",
        );
        let mut library = Library::new();

        let Err(LibraryError::Semantic(error)) = library.process_module("module", &module) else {
            panic!("registering should fail");
        };
        assert_eq!(error.to_string(), "duplicate symbol 'helper'");
    }

    #[test]
    fn registering_checks_the_signals_clause_without_analysis() {
        let mut library = Library::new();
        for (src, expected) in [
            (
                "p = proc() signals (e, e)\nend p\n",
                "duplicate exception 'e' in signals clause",
            ),
            (
                "p = proc() signals (failure(string))\nend p\n",
                "'failure' is implicit and can't be listed in a signals clause",
            ),
        ] {
            let module = crate::testing::utils::parse_str(src);
            let Err(LibraryError::Semantic(error)) = library.process_module("module", &module)
            else {
                panic!("registering {src:?} should fail");
            };
            assert_eq!(error.to_string(), expected);
            assert_eq!(library, Library::new());
        }
    }

    #[test]
    fn multi_name_declaration_expands_to_one_argument_per_name() {
        let mut library = Library::new();
        let module = Module {
            equates: Vec::new(),
            components: vec![procedure(
                "proc",
                vec![Decl {
                    names: vec!["i".to_owned(), "j".to_owned()],
                    typ: ast::TypeSpec::Int,
                }],
            )],
        };

        library.process_module("module", &module).unwrap();

        assert_eq!(
            library.get_proc("proc"),
            Ok(&Abstraction::Routine {
                name: "proc".to_owned(),
                signature: Signature {
                    args: vec![TypeSpec::Int, TypeSpec::Int],
                    outputs: Outputs::Returns(Vec::new()),
                    signals: Vec::new(),
                },
                convention: Convention::Native,
            })
        );
    }

    #[test]
    fn equate_files_share_one_environment() {
        use crate::semantic::const_eval::ConstValue;
        use crate::testing::utils::register_equate_file_str;
        let mut library = Library::new();
        register_equate_file_str(&mut library, "n = 10").unwrap();
        register_equate_file_str(&mut library, "m = n * 2").unwrap();
        assert_eq!(
            library.equate("m"),
            Some(&Binding::Constant {
                typ: TypeSpec::Int,
                value: ConstValue::Int(20),
            })
        );
        let before = library.clone();

        for (src, expected) in [
            ("fresh = 1\nn = 3", "duplicate symbol 'n'"),
            ("fresh = 1\nbad = missing", "undefined symbol 'missing'"),
        ] {
            let Err(LibraryError::Semantic(error)) = register_equate_file_str(&mut library, src)
            else {
                panic!("{src:?} should fail");
            };
            assert_eq!(error.to_string(), expected);
            assert_eq!(library, before, "{src:?}");
        }
    }

    #[test]
    fn working_dir_is_already_defined_in_the_library() {
        let mut lib = Library::new();
        let module = crate::testing::utils::parse_str(include_str!(
            "test_inputs/library/duplicate_working_dir.clu"
        ));
        assert_eq!(
            lib.process_module("test", &module),
            Err(LibraryError::DuplicateName("working_dir".into()))
        );
        assert!(matches!(
            lib.resolve("working_dir"),
            Some((
                Abstraction::Routine { .. },
                super::LinkTarget::Runtime("CLU_RT_working_dir")
            ))
        ));
    }

    #[test]
    fn stream_is_already_defined_in_the_library() {
        use crate::testing::utils::parse_str;
        for src in [
            "stream = proc () end stream",
            "stream = cluster is create rep = int create = proc () end create end stream",
        ] {
            let mut library = Library::default();
            let module = parse_str(src);
            assert_eq!(
                library.process_module("test", &module),
                Err(LibraryError::DuplicateName("stream".to_owned()))
            );
        }
    }

    #[test]
    fn equate_files_and_procedures_cannot_share_a_name() {
        use crate::testing::utils::register_equate_file_str;
        let mut library = Library::new();
        register_equate_file_str(&mut library, "helper = 1").unwrap();

        assert_eq!(
            library.add_native_proc("helper", "module", Vec::new(), Vec::new(), Vec::new()),
            Err(LibraryError::DuplicateName("helper".to_owned()))
        );
        library
            .add_native_proc("other", "module", Vec::new(), Vec::new(), Vec::new())
            .unwrap();
        assert_eq!(
            register_equate_file_str(&mut library, "late = 3"),
            Err(LibraryError::EquatesAfterProcedures)
        );
    }

    #[test]
    fn bare_generic_cluster_is_rejected_before_and_after_registration() {
        use crate::testing::utils::parse_str;
        let mut library = Library::new();
        let cluster = parse_str(
            "box = cluster [t: type] is get rep = t get = proc (x: cvt) returns (t) return (x) end get end box",
        );
        let user = parse_str("read = proc (x: box) end read");
        library.declare_clusters("box", &cluster).unwrap();
        for registered in [false, true] {
            if registered {
                library.process_module("box", &cluster).unwrap();
            }
            let before = library.clone();
            assert_eq!(
                library.process_module("user", &user),
                Err(LibraryError::Semantic(SemanticError::MissingParameters(
                    "box".into()
                )))
            );
            assert_eq!(library, before);
        }
    }

    #[test]
    fn cluster_registration_cannot_change_whether_parameters_are_required() {
        use crate::testing::utils::parse_str;
        let ordinary = parse_str("box = cluster is get rep = int get = proc () end get end box");
        let generic =
            parse_str("box = cluster [t: type] is get rep = t get = proc () end get end box");
        for (declared, changed) in [(&ordinary, &generic), (&generic, &ordinary)] {
            let mut library = Library::new();
            library.declare_clusters("box", declared).unwrap();
            let before = library.clone();
            assert_eq!(
                library.process_module("box", changed),
                Err(LibraryError::DuplicateName("box".into()))
            );
            assert_eq!(library, before);
            library.process_module("box", declared).unwrap();
        }
    }

    #[test]
    fn registers_top_level_and_cluster_iterators() {
        use std::sync::Arc;

        let module = crate::testing::utils::parse_str(
            "count = iter (n: int) yields (int) signals (oops)
             end count

             bag = cluster is elements
                 rep = array[int]
                 elements = iter (b: cvt) yields (cvt)
                 end elements
             end bag",
        );
        let mut library = Library::new();
        library.process_module("module", &module).unwrap();

        assert_eq!(
            library.get_iter("count"),
            Ok(&Abstraction::Routine {
                name: "count".to_owned(),
                signature: Signature {
                    args: vec![TypeSpec::Int],
                    outputs: Outputs::Yields(vec![TypeSpec::Int]),
                    signals: vec![ExceptionSpec {
                        name: "oops".to_owned(),
                        types: Vec::new(),
                    }],
                },
                convention: Convention::Native,
            })
        );
        assert_eq!(
            library.get_proc("count"),
            Err(LibraryError::WrongAbstraction("count".to_owned()))
        );
        assert_eq!(
            library.get_iter("bag"),
            Err(LibraryError::WrongAbstraction("bag".to_owned()))
        );
        let bag_type = TypeSpec::Cluster(Arc::new("bag".to_owned().into()));
        let routine = &library.cluster("bag").unwrap()["elements"];
        assert!(routine.exported);
        assert_eq!(
            routine.signature,
            Signature {
                args: vec![bag_type.clone()],
                outputs: Outputs::Yields(vec![bag_type]),
                signals: Vec::new(),
            }
        );
    }
}
