use std::collections::HashMap;

use crate::parser::ast;

use super::error::SemanticError;
use super::sem_tree::{
    Decl, Expression, Module, Procedure, Statement, TopLevelItem, TypeSpec, TypedExpression,
};
use super::typing::{self, can_cast};

pub struct Analyzer {
    local_scope: HashMap<String, super::sem_tree::TypeSpec>,
}

impl Analyzer {
    pub fn new() -> Self {
        Analyzer {
            local_scope: HashMap::new(),
        }
    }

    pub fn reset_local_scope(&mut self) {
        self.local_scope.clear();
    }

    pub fn add_to_local_scope(&mut self, name: String, typ: super::sem_tree::TypeSpec) {
        self.local_scope.insert(name, typ);
    }

    pub fn in_scope(&self, name: &str) -> bool {
        self.local_scope.contains_key(name)
    }

    pub fn get_type(&self, name: &str) -> Option<&super::sem_tree::TypeSpec> {
        self.local_scope.get(name)
    }

    pub fn analyze(&mut self, ast: &ast::Module) -> Result<Module, SemanticError> {
        self.process_module(ast)
    }

    fn process_module(&mut self, ast: &ast::Module) -> Result<Module, SemanticError> {
        Ok(Module {
            component: self.process_top_level(&ast.component)?,
        })
    }

    fn process_top_level(
        &mut self,
        ast: &ast::TopLevelItem,
    ) -> Result<TopLevelItem, SemanticError> {
        match ast {
            ast::TopLevelItem::Procedure(p) => {
                Ok(TopLevelItem::Procedure(self.process_procedure(p)?))
            }
        }
    }

    fn process_procedure(&mut self, ast: &ast::Procedure) -> Result<Procedure, SemanticError> {
        let mut args = vec![];
        for a in &ast.arg_list {
            args.push(self.process_declaration(a)?);
        }

        let mut rets = vec![];
        for r in &ast.returns {
            rets.push(self.process_typespec(r)?);
        }
        Ok(Procedure {
            name: ast.name.clone(),
            arg_list: args,
            returns: rets,
            body: self.process_routine_body(&ast.body)?,
        })
    }

    fn process_routine_body(
        &mut self,
        ast: &ast::RoutineBody,
    ) -> Result<super::sem_tree::RoutineBody, SemanticError> {
        let mut statements = vec![];
        for s in &ast.statements {
            statements.push(self.process_statement(s)?);
        }
        Ok(super::sem_tree::RoutineBody { statements })
    }

    fn process_statement(
        &mut self,
        ast: &ast::Statement,
    ) -> Result<super::sem_tree::Statement, SemanticError> {
        match ast {
            ast::Statement::Return(exprs) => {
                let mut expressions = vec![];
                for e in exprs {
                    expressions.push(self.process_expression(e)?);
                }
                Ok(Statement::Return(expressions))
            }
            ast::Statement::InitializeVariable { name, typ, exp } => {
                if self.in_scope(name) {
                    return Err(SemanticError::DuplicateSymbol(name.clone()));
                }
                let my_type = self.process_typespec(typ)?;
                let initializer: TypedExpression = self.process_expression(exp)?;
                self.add_to_local_scope(name.clone(), my_type.clone());

                if initializer.typ != my_type {
                    return Err(SemanticError::TypeMismatch(
                        format!("{:?}", initializer.typ),
                        format!("{:?}", self.process_typespec(typ)?),
                    ));
                }

                Ok(Statement::InitializeVariable {
                    name: name.clone(),
                    typ: my_type,
                    exp: initializer,
                })
            }
            ast::Statement::If {
                condition,
                then,
                else_,
            } => {
                let cond = self.process_expression(condition)?;

                if cond.typ != TypeSpec::Bool {
                    return Err(SemanticError::TypeMismatch(
                        format!("{:?}", cond.typ),
                        "Bool".to_string(),
                    ));
                }

                let then_body = self.process_body(then)?;
                let else_body = match else_ {
                    Some(b) => Some(self.process_body(b)?),
                    None => None,
                };
                Ok(Statement::If {
                    condition: cond,
                    then: then_body,
                    else_: else_body,
                })
            }
            ast::Statement::Decl { vars, typ } => {
                for v in vars {
                    if self.in_scope(v) {
                        return Err(SemanticError::DuplicateSymbol(v.clone()));
                    }
                    self.add_to_local_scope(v.clone(), self.process_typespec(typ)?);
                }
                Ok(Statement::Decl {
                    vars: vars.clone(),
                    typ: self.process_typespec(typ)?,
                })
            }
            ast::Statement::Assign { name, exp } => {
                if !self.in_scope(name) {
                    return Err(SemanticError::UndefinedSymbol(name.clone()));
                }
                let my_type = self.get_type(name).unwrap().clone();
                let initializer = self.process_expression(exp)?;
                if initializer.typ != my_type {
                    return Err(SemanticError::TypeMismatch(
                        format!("{:?}", initializer.typ),
                        format!("{:?}", my_type),
                    ));
                }
                Ok(Statement::Assign {
                    name: name.clone(),
                    exp: initializer,
                })
            }
        }
    }

    fn process_body(&mut self, ast: &ast::Body) -> Result<super::sem_tree::Body, SemanticError> {
        let mut statements = vec![];
        for s in &ast.statements {
            statements.push(self.process_statement(s)?);
        }
        Ok(super::sem_tree::Body { statements })
    }

    fn process_expression(
        &self,
        ast: &ast::Expression,
    ) -> Result<super::sem_tree::TypedExpression, SemanticError> {
        let exp = match ast {
            ast::Expression::UnaryExp { op, exp } => Expression::UnaryExp {
                op: op.clone(),
                exp: Box::new(self.process_expression(exp)?),
            },
            ast::Expression::BinaryExp { op, left, right } => Expression::BinaryExp {
                op: op.clone(),
                left: Box::new(self.process_expression(left)?),
                right: Box::new(self.process_expression(right)?),
            },
            ast::Expression::Primary(p) => match p {
                &ast::Primary::BoolLiteral(b) => {
                    Expression::Primary(super::sem_tree::Primary::BoolLiteral(b))
                }
                ast::Primary::IntLiteral(i) => {
                    Expression::Primary(super::sem_tree::Primary::IntLiteral(i.clone()))
                }
                ast::Primary::RealLiteral(r) => {
                    Expression::Primary(super::sem_tree::Primary::RealLiteral(r.clone()))
                }
                ast::Primary::Identifier(name) => {
                    if !self.in_scope(name) {
                        return Err(SemanticError::UndefinedSymbol(name.clone()));
                    }
                    Expression::Primary(super::sem_tree::Primary::Identifier(name.clone()))
                }
                _ => todo!(),
            },
        };
        let te = self.add_type_to_expression(&exp)?;
        Ok(te)
    }

    fn add_type_to_expression(&self, exp: &Expression) -> Result<TypedExpression, SemanticError> {
        let typ = match exp {
            Expression::Primary(p) => match p {
                super::sem_tree::Primary::IntLiteral(_) => super::sem_tree::TypeSpec::Int,
                super::sem_tree::Primary::RealLiteral(_) => super::sem_tree::TypeSpec::Real,
                super::sem_tree::Primary::BoolLiteral(_) => super::sem_tree::TypeSpec::Bool,
                super::sem_tree::Primary::Identifier(name) => self
                    .get_type(name)
                    .ok_or(SemanticError::UndefinedSymbol(name.clone()))?
                    .clone(),
                _ => todo!(),
            },
            Expression::UnaryExp { op, exp } => exp.typ.clone(),
            Expression::BinaryExp { op, left, right } => {
                // This is messy, but handle the implicit casting here
                if left.typ != right.typ {
                    if can_cast(&right.typ, &left.typ) {
                        let new_right = typing::cast_expression(right, &left.typ)?;
                        let new_binary = Expression::BinaryExp {
                            op: op.clone(),
                            left: left.clone(),
                            right: Box::new(new_right),
                        };
                        return Ok(TypedExpression {
                            typ: left.typ.clone(),
                            exp: new_binary,
                        });
                    } else if can_cast(&left.typ, &right.typ) {
                        let new_left = typing::cast_expression(left, &right.typ)?;
                        let new_binary = Expression::BinaryExp {
                            op: op.clone(),
                            left: Box::new(new_left),
                            right: right.clone(),
                        };
                        return Ok(TypedExpression {
                            typ: right.typ.clone(),
                            exp: new_binary,
                        });
                    } else {
                        return Err(SemanticError::TypeMismatch(
                            format!("{:?}", left.typ),
                            format!("{:?}", right.typ),
                        ));
                    }
                }
                if op.is_boolean() {
                    TypeSpec::Bool
                } else {
                    left.typ.clone()
                }
            }
            Expression::Cast { typ, .. } => typ.clone(),
        };
        Ok(TypedExpression {
            typ,
            exp: exp.clone(),
        })
    }

    fn process_typespec(
        &self,
        ast: &ast::TypeSpec,
    ) -> Result<super::sem_tree::TypeSpec, SemanticError> {
        match ast {
            ast::TypeSpec::Int => Ok(super::sem_tree::TypeSpec::Int),
            ast::TypeSpec::Real => Ok(super::sem_tree::TypeSpec::Real),
            &ast::TypeSpec::Bool => Ok(super::sem_tree::TypeSpec::Bool),
            _ => todo!(),
        }
    }
    fn process_declaration(&self, ast: &ast::Decl) -> Result<Decl, SemanticError> {
        Ok(Decl {
            names: ast.names.clone(),
            typ: self.process_typespec(&ast.typ)?,
        })
    }
}
