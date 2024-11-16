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

    fn desugar_procedure(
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

    fn desugar_routine_body(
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

    fn desugar_statement(
        &mut self,
        statement: &super::sem_tree::Statement,
    ) -> super::sem_tree::Statement {
        match statement {
            super::sem_tree::Statement::Return(vec) => {
                let mut statements = vec![];
                for statement in vec {
                    let statement = self.desugar_expression(statement);
                    statements.push(statement)
                }
                return super::sem_tree::Statement::Return(statements);
            }
            super::sem_tree::Statement::InitializeVariable { name, typ, exp } => {
                let exp = self.desugar_expression(exp);
                return super::sem_tree::Statement::InitializeVariable {
                    name: name.clone(),
                    typ: typ.clone(),
                    exp: exp,
                };
            }
            super::sem_tree::Statement::Assign { name, exp } => {
                let exp = self.desugar_expression(exp);
                return super::sem_tree::Statement::Assign {
                    name: name.clone(),
                    exp: exp,
                };
            }
            super::sem_tree::Statement::If {
                condition,
                then,
                else_,
            } => {
                let condition = self.desugar_expression(condition);
                let then = self.desugar_body(then);
                let else_ = match else_ {
                    Some(e) => Some(self.desugar_body(e)),
                    None => None,
                };
                return super::sem_tree::Statement::If {
                    condition: condition,
                    then: then,
                    else_: else_,
                };
            }
            super::sem_tree::Statement::Invocation { target, args } => {
                let target = self.desugar_primary(target);
                let mut new_args: Vec<super::sem_tree::TypedExpression> = vec![];
                for arg in args {
                    let arg = self.desugar_expression(&arg);
                    new_args.push(arg.clone());
                }
                return super::sem_tree::Statement::Invocation {
                    target: Box::new(target),
                    args: new_args,
                };
            }
            _ => statement.clone(),
        }
    }

    fn desugar_body(&mut self, body: &super::sem_tree::Body) -> super::sem_tree::Body {
        let mut statements = vec![];
        for statement in &body.statements {
            let statement = self.desugar_statement(statement);
            statements.push(statement);
        }
        return super::sem_tree::Body {
            statements: statements,
        };
    }

    fn desugar_expression(
        &mut self,
        expr: &super::sem_tree::TypedExpression,
    ) -> super::sem_tree::TypedExpression {
        expr.clone()
    }

    fn desugar_primary(&mut self, primary: &super::sem_tree::Primary) -> super::sem_tree::Primary {
        primary.clone()
    }
}
