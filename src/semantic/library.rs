/// CLU Library support.  Libraries are the way that CLU keeps track of the various abstractions.
/// The format we use here is unique to cluck.  It also keeps track of what calling convention it
/// uses -- whether it is something native or something that is done with the ffi.
use std::collections::HashMap;
use std::fmt;

use crate::parser::ast::TypeSpec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Convention {
    Native,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryError {
    /// The name is bound, but not to the kind of abstraction the caller expected.
    WrongAbstraction(String),
    /// No abstraction is bound to this name.
    NotFound(String),
    DuplicateName(String),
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

    pub fn set_definition_module(&mut self, abs_name: String, mod_name: String) {
        self.definitions.insert(abs_name, mod_name);
    }

    pub fn get_definition_module(&self, abs_name: &str) -> Option<String> {
        self.definitions.get(abs_name).cloned()
    }

    pub fn process_module(
        &mut self,
        mod_name: &str,
        module: &crate::parser::ast::Module,
    ) -> Result<(), LibraryError> {
        // Stage additions on a clone so a failure partway through (e.g. a duplicate name) leaves
        // `self` untouched rather than holding only part of this module's procs.
        let mut staged = self.clone();
        for item in &module.components {
            match &item.node {
                crate::parser::ast::TopLevelItem::Procedure(procedure) => {
                    staged.add_native_proc(
                        &procedure.name,
                        mod_name,
                        procedure
                            .arg_list
                            .iter()
                            .flat_map(|decl| decl.expand())
                            .cloned()
                            .collect(),
                        procedure.returns.clone(),
                    )?;
                }
            }
        }
        *self = staged;
        Ok(())
    }

    pub fn stable_string(&self) -> String {
        let mut sorted_lib: Vec<_> = self.lib.iter().collect();
        sorted_lib.sort_by(|a, b| a.0.cmp(b.0));

        let mut sorted_def: Vec<_> = self.definitions.iter().collect();
        sorted_def.sort_by(|a, b| a.0.cmp(b.0));

        format!("lib: {:#?}\n definitions: {:#?}", sorted_lib, sorted_def)
    }
}
