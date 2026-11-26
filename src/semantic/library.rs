//! CLU library support for abstractions and their calling conventions.

use std::collections::{HashMap, HashSet};
use std::fmt;

use super::error::SemanticError;
use super::sem_tree::TypeSpec;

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
    Proc {
        name: String,
        args: Vec<TypeSpec>,
        returns: Vec<TypeSpec>,
        convention: Convention,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum LibraryError {
    /// The name is bound, but not to the kind of abstraction the caller expected.
    WrongAbstraction(String),
    /// No abstraction is bound to this name.
    NotFound(String),
    DuplicateName(String),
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
            LibraryError::Semantic(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for LibraryError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    lib: HashMap<String, Abstraction>,
    definitions: HashMap<String, String>,
}

impl Default for Library {
    fn default() -> Self {
        Self::new()
    }
}

impl Library {
    /// Create a new empty library.
    pub fn new() -> Library {
        Library {
            lib: HashMap::new(),
            definitions: HashMap::new(),
        }
    }

    /// Register a native proc and its defining module together, so every abstraction in `lib`
    /// is guaranteed to have a matching entry in `definitions` — callers (e.g. `get_definition_module`)
    /// can then rely on that invariant instead of handling a missing definition module.
    pub fn add_native_proc(
        &mut self,
        name: &str,
        mod_name: &str,
        args: Vec<TypeSpec>,
        returns: Vec<TypeSpec>,
    ) -> Result<(), LibraryError> {
        if self.lib.contains_key(name) {
            return Err(LibraryError::DuplicateName(name.to_owned()));
        }
        self.lib.insert(
            name.to_owned(),
            Abstraction::Proc {
                name: name.to_owned(),
                args,
                returns,
                convention: Convention::Native,
            },
        );
        self.set_definition_module(name.to_owned(), mod_name.to_owned());
        Ok(())
    }

    /// Look up a proc by name. `Abstraction` currently has only the `Proc` variant, so any hit
    /// is a proc — `WrongAbstraction` is reserved for when more variants exist.
    pub fn get_proc(&self, name: &str) -> Result<&Abstraction, LibraryError> {
        self.lib
            .get(name)
            .ok_or_else(|| LibraryError::NotFound(name.to_owned()))
    }

    /// Record which module defines a given abstraction.
    pub fn set_definition_module(&mut self, abs_name: String, mod_name: String) {
        self.definitions.insert(abs_name, mod_name);
    }

    /// Retrieve the name of the module that defines the given abstraction.
    pub fn get_definition_module(&self, abs_name: &str) -> Option<String> {
        self.definitions.get(abs_name).cloned()
    }

    /// Register all procedures from a parsed module into the library.
    pub fn process_module(
        &mut self,
        mod_name: &str,
        module: &crate::parser::ast::Module,
    ) -> Result<(), LibraryError> {
        // Validate every name before mutating `self`, preserving the all-or-nothing guarantee
        // without cloning the library.
        let mut names = HashSet::new();
        for item in &module.components {
            match &item.node {
                crate::parser::ast::TopLevelItem::Procedure(procedure) => {
                    if self.lib.contains_key(&procedure.name)
                        || !names.insert(procedure.name.as_str())
                    {
                        return Err(LibraryError::DuplicateName(procedure.name.clone()));
                    }
                }
            }
        }

        let signatures = super::analyzer::Analyzer::resolve_signatures(module)
            .map_err(LibraryError::Semantic)?;
        for (item, signature) in module.components.iter().zip(signatures) {
            let crate::parser::ast::TopLevelItem::Procedure(procedure) = &item.node;
            self.add_native_proc(&procedure.name, mod_name, signature.args, signature.returns)?;
        }
        Ok(())
    }

    /// Return a deterministic string representation of the library, for snapshot testing.
    pub fn stable_string(&self) -> String {
        let mut sorted_lib: Vec<_> = self.lib.iter().collect();
        sorted_lib.sort_by(|a, b| a.0.cmp(b.0));

        let mut sorted_def: Vec<_> = self.definitions.iter().collect();
        sorted_def.sort_by(|a, b| a.0.cmp(b.0));

        format!("lib: {:#?}\n definitions: {:#?}", sorted_lib, sorted_def)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ast::{self, Decl, Module, Procedure, RoutineBody, Spanned, TopLevelItem};

    fn procedure(name: &str, arg_list: Vec<Decl>) -> Spanned<TopLevelItem> {
        Spanned::new(
            TopLevelItem::Procedure(Procedure {
                name: name.to_owned(),
                arg_list,
                returns: Vec::new(),
                body: RoutineBody {
                    equates: Vec::new(),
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
            .add_native_proc("existing", "original", vec![TypeSpec::Bool], Vec::new())
            .unwrap();
        let before = library.stable_string();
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
        assert_eq!(library.stable_string(), before);
    }

    #[test]
    fn duplicate_module_name_inserts_neither_procedure() {
        let mut library = Library::new();
        let before = library.stable_string();
        let module = Module {
            equates: Vec::new(),
            components: vec![
                procedure("duplicate", Vec::new()),
                procedure("duplicate", Vec::new()),
            ],
        };

        assert_eq!(
            library.process_module("module", &module),
            Err(LibraryError::DuplicateName("duplicate".to_owned()))
        );
        assert_eq!(library.stable_string(), before);
        assert_eq!(
            library.get_proc("duplicate"),
            Err(LibraryError::NotFound("duplicate".to_owned()))
        );
    }

    #[test]
    fn unresolved_signature_type_inserts_no_procedure() {
        let mut library = Library::new();
        let before = library.stable_string();
        let mut broken = procedure("broken", Vec::new());
        let TopLevelItem::Procedure(proc) = &mut broken.node;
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
        assert_eq!(library.stable_string(), before);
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
            Ok(&Abstraction::Proc {
                name: "proc".to_owned(),
                args: vec![TypeSpec::Int, TypeSpec::Int],
                returns: Vec::new(),
                convention: Convention::Native,
            })
        );
    }
}
