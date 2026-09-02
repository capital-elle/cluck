//! Module to handle the de-sugaring phase of semantic analysis. This phase focuses on simplifying
//! the AST by removing syntactic sugar and replacing it with more explicit constructs. Some of these
//! (like a ** b-> foo$pow(a, b)) are defined in the language spec, while others (like array construction)
//! are defined by our standard library and useful there.

use super::sem_tree::{Module, Statement};

#[derive(Default)]
pub struct Desugar {}

impl Desugar {
    /// Create a new desugarer.
    pub fn new() -> Desugar {
        Desugar {}
    }

    /// Desugar a semantic module, simplifying syntactic sugar.
    pub fn desugar_module(&mut self, module: Module) -> Module {
        let components = module
            .components
            .into_iter()
            .map(|item| match item {
                super::sem_tree::TopLevelItem::Procedure(proc) => {
                    super::sem_tree::TopLevelItem::Procedure(self.desugar_procedure(proc))
                }
            })
            .collect();
        Module {
            components,
            external_prototypes: module.external_prototypes,
        }
    }

    /// Desugar a procedure definition.
    fn desugar_procedure(
        &mut self,
        proc: super::sem_tree::Procedure,
    ) -> super::sem_tree::Procedure {
        super::sem_tree::Procedure {
            body: self.desugar_routine_body(proc.body),
            ..proc
        }
    }

    /// Desugar a routine body's statements.
    fn desugar_routine_body(
        &mut self,
        body: super::sem_tree::RoutineBody,
    ) -> super::sem_tree::RoutineBody {
        super::sem_tree::RoutineBody {
            statements: body
                .statements
                .into_iter()
                .map(|s| self.desugar_statement(s))
                .collect(),
        }
    }

    fn desugar_statement(&mut self, statement: Statement) -> Statement {
        match statement {
            Statement::Return(exprs) => Statement::Return(
                exprs
                    .into_iter()
                    .map(|e| self.desugar_expression(e))
                    .collect(),
            ),
            Statement::InitializeVariable { name, typ, exp } => Statement::InitializeVariable {
                name,
                typ,
                exp: self.desugar_expression(exp),
            },
            Statement::Assign { name, exp } => Statement::Assign {
                name,
                exp: self.desugar_expression(exp),
            },
            Statement::If {
                condition,
                then,
                else_,
            } => Statement::If {
                condition: self.desugar_expression(condition),
                then: self.desugar_body(then),
                else_: else_.map(|e| self.desugar_body(e)),
            },
            Statement::Invocation { target, args } => Statement::Invocation {
                target: self.desugar_primary(target),
                args: args
                    .into_iter()
                    .map(|arg| self.desugar_expression(arg))
                    .collect(),
            },
            Statement::Decl { .. } => statement,
        }
    }

    fn desugar_body(&mut self, body: super::sem_tree::Body) -> super::sem_tree::Body {
        super::sem_tree::Body {
            statements: body
                .statements
                .into_iter()
                .map(|s| self.desugar_statement(s))
                .collect(),
        }
    }

    fn desugar_expression(
        &mut self,
        expr: super::sem_tree::TypedExpression,
    ) -> super::sem_tree::TypedExpression {
        expr
    }

    fn desugar_primary(&mut self, primary: super::sem_tree::Primary) -> super::sem_tree::Primary {
        primary
    }
}
