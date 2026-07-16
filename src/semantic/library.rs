/// CLU Library support.  Libraries are the way that CLU keeps track of the various abstractions.
/// The format we use here is unique to cluck.  It also keeps track of what calling convention it
/// uses -- whether it is something native or something that is done with the ffi.
use std::collections::HashMap;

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
pub enum Error {
    WrongAbstraction,
    DuplicateName,
}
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

    pub fn add_native_proc(
        &mut self,
        name: &str,
        args: Vec<TypeSpec>,
        returns: Vec<TypeSpec>,
    ) -> Result<(), Error> {
        if self.lib.contains_key(name) {
            return Err(Error::DuplicateName);
        }
        self.lib.insert(
            name.to_owned(),
            Abstraction::Proc {
                name: name.to_owned(),
                args: args.clone(),
                returns: returns.clone(),
                convention: Convention::Native,
            },
        );
        Ok(())
    }

    // `Abstraction` currently has only the `Proc` variant, so any hit is a proc.
    // TODO(quality-plan Phase 2): redesign this API — a missing name should not be
    // `WrongAbstraction`, and callers shouldn't need `.unwrap().unwrap()`.
    pub fn get_proc(&self, name: &str) -> Option<Result<Abstraction, Error>> {
        match self.lib.get(name) {
            Some(abs) => Some(Ok(abs.clone())),
            None => Some(Err(Error::WrongAbstraction)),
        }
    }

    pub fn set_defination_module(&mut self, abs_name: String, mod_name: String) {
        self.definitions.insert(abs_name, mod_name);
    }

    pub fn get_defination_module(&self, abs_name: &str) -> Option<String> {
        self.definitions.get(abs_name).cloned()
    }

    pub fn process_module(
        &mut self,
        mod_name: &str,
        module: &crate::parser::ast::Module,
    ) -> Result<(), Error> {
        for item in &module.component {
            match item {
                crate::parser::ast::TopLevelItem::Procedure(procedure) => {
                    self.add_native_proc(
                        &procedure.name,
                        procedure
                            .arg_list
                            .iter()
                            .flat_map(|decl| decl.expand())
                            .collect(),
                        procedure.returns.clone(),
                    )?;
                    self.set_defination_module(procedure.name.clone(), mod_name.to_owned());
                }
            }
        }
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
