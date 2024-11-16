use std::collections::HashSet;

use super::sem_tree::{Module, Prototype};

/// Module to handle the de-sugaring phase of semantic analysis.  This phase foucses on simplifying
/// the AST by removing syntactic sugar and replacing it with more explicit constructs.  Some of these
/// (like a ** b-> foo$pow(a, b)) are defined in the language spec, while others (like array construction)
/// are defined by our standard library and useful there.

pub struct Desugar {
    pub invocations: HashSet<String>,
    pub protos_used: Vec<Prototype>,
}

impl Desugar {
    pub fn new() -> Desugar {
        return Desugar {
            invocations: HashSet::new(),
            protos_used: vec![],
        };
    }

    pub fn desugar_module(&mut self, module: &Module) -> Module {
        let mut items = vec![];
        for component in &module.component {
            match component {
                super::sem_tree::TopLevelItem::Procedure(proc) => {
                    let proc = self.desugar_procedure(proc);
                    items.push(super::sem_tree::TopLevelItem::Procedure(proc));
                }
            }
        }
        let mut protos = module.external_prototypes.clone();
        protos.extend(self.protos_used.clone());
        return Module {
            component: items,
            external_prototypes: protos,
        };
    }

    pub fn desugar_procedure(
        &mut self,
        proc: &super::sem_tree::Procedure,
    ) -> super::sem_tree::Procedure {
        let body = self.desugar_routine_body(&proc.body);
        return super::sem_tree::Procedure {
            name: proc.name.clone(),
            arg_list: proc.arg_list.clone(),
            returns: proc.returns.clone(),
            body: body,
        };
    }

    pub fn desugar_routine_body(
        &mut self,
        body: &super::sem_tree::RoutineBody,
    ) -> super::sem_tree::RoutineBody {
        let mut statements = vec![];
        for statement in &body.statements {
            let statement = self.desugar_statement(statement);
            statements.push(statement);
        }
        return super::sem_tree::RoutineBody {
            statements: statements,
        };
    }

    pub fn desugar_statement(
        &mut self,
        statement: &super::sem_tree::Statement,
    ) -> super::sem_tree::Statement {
        return statement.clone();
    }
}
