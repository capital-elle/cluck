use std::collections::HashMap;

use crate::parser::ast;

use super::desugar;
use super::error::SemanticError;
use super::library::{Abstraction, Library};
use super::sem_tree::{
    Decl, Expression, Module, Procedure, Statement, TopLevelItem, TypeSpec, TypedExpression,
};

#[derive(Debug)]
pub struct Analyzer {
    module_name: String,
    lib: Library,
    cur_module: Option<Abstraction>,
    scope_list: Vec<HashMap<String, super::sem_tree::TypeSpec>>,
    invocations: Vec<String>,
}

impl Analyzer {
    pub fn new(name: &str, lib: &Library) -> Self {
        Analyzer {
            module_name: name.to_owned(),
            lib: lib.clone(),
            cur_module: None,
            scope_list: vec![HashMap::new()],
            invocations: vec![],
        }
    }

    /// Begin a new scope
    pub fn new_scope(&mut self) {
        self.scope_list.push(HashMap::new())
    }

    /// End the current scope and return the the previous one.
    pub fn pop_scope(&mut self) {
        self.scope_list.pop();
    }

    fn cur_scope(&mut self) -> &mut HashMap<String, super::sem_tree::TypeSpec> {
        let size = self.scope_list.len();
        self.scope_list.get_mut(size - 1).unwrap()
    }

    pub fn add_to_current_scope(&mut self, name: String, typ: super::sem_tree::TypeSpec) {
        self.cur_scope().insert(name, typ);
    }

    pub fn in_scope(&self, name: &str) -> bool {
        for scope in &self.scope_list {
            if scope.contains_key(name) {
                return true;
            }
        }
        false
    }

    /// Get the type for a specified variable.  This will find the one that is closest to the
    /// current scope.  This isn't important, since CLU does not allow shadowing, but we do this
    /// to be consistent to how we think about the problem.
    pub fn get_type(&self, name: &str) -> Option<&super::sem_tree::TypeSpec> {
        for scope in self.scope_list.iter().rev() {
            if scope.contains_key(name) {
                return Some(&scope[name]);
            }
        }
        None
    }

    pub fn analyze(&mut self, ast: &ast::Module) -> Result<Module, SemanticError> {
        let module = self.process_module(ast)?;
        let mut desugar = desugar::Desugar::new();
        Ok(desugar.desugar_module(&module))
    }

    fn process_module(&mut self, ast: &ast::Module) -> Result<Module, SemanticError> {
        let mut tli_list = vec![];
        for item in &ast.component {
            let processed_item = self.process_top_level(item)?;
            tli_list.push(processed_item);
        }
        let protos = self.process_prototypes()?;
        let extern_protos: Vec<_> = protos
            .iter()
            .filter(|p| {
                // A prototype with no recorded definition module (e.g. a native/FFI proc) is
                // treated as external, since it isn't defined in this module either way.
                self.lib
                    .get_definition_module(&p.name)
                    .is_none_or(|m| m != self.module_name)
            })
            .cloned()
            .collect();
        Ok(Module {
            component: tli_list,
            external_prototypes: extern_protos,
        })
    }

    fn process_top_level(
        &mut self,
        ast: &ast::TopLevelItem,
    ) -> Result<TopLevelItem, SemanticError> {
        match ast {
            ast::TopLevelItem::Procedure(p) => {
                let my_mod = self
                    .lib
                    .get_proc(&p.name)
                    .map_err(|_| SemanticError::UndefinedSymbol(p.name.clone()))?
                    .clone();
                self.cur_module = Some(my_mod);
                Ok(TopLevelItem::Procedure(self.process_procedure(p)?))
            }
        }
    }

    fn process_prototypes(&mut self) -> Result<Vec<super::sem_tree::Prototype>, SemanticError> {
        let mut protos = vec![];
        let mut unique_invocations: Vec<String> = self.invocations.clone();
        unique_invocations.sort();
        unique_invocations.dedup();
        for name in unique_invocations {
            let proc = self
                .lib
                .get_proc(&name)
                .map_err(|_| SemanticError::UndefinedSymbol(name.clone()))?;
            let Abstraction::Proc { args, returns, .. } = proc;
            {
                let my_args = args
                    .iter()
                    .map(|a| self.process_typespec(a))
                    .collect::<Result<_, _>>()?;
                let my_returns = returns
                    .iter()
                    .map(|a| self.process_typespec(a))
                    .collect::<Result<_, _>>()?;
                let my_proto = super::sem_tree::Prototype {
                    name: name.clone(),
                    args: my_args,
                    returns: my_returns,
                };
                protos.push(my_proto.clone());
            }
        }
        Ok(protos)
    }
    fn process_procedure(&mut self, ast: &ast::Procedure) -> Result<Procedure, SemanticError> {
        self.new_scope();
        let mut args = vec![];
        for a in &ast.arg_list {
            args.push(self.process_declaration(a)?);
        }
        for a in &args {
            for v in &a.names {
                self.add_to_current_scope(v.clone(), a.typ.clone());
            }
        }

        let mut rets = vec![];
        for r in &ast.returns {
            rets.push(self.process_typespec(r)?);
        }

        let proc = Procedure {
            name: ast.name.clone(),
            arg_list: args,
            returns: rets,
            body: self.process_routine_body(&ast.body)?,
        };
        self.pop_scope();
        Ok(proc)
    }

    fn process_routine_body(
        &mut self,
        ast: &ast::RoutineBody,
    ) -> Result<super::sem_tree::RoutineBody, SemanticError> {
        let mut statements = vec![];
        self.new_scope();
        for s in &ast.statements {
            statements.push(self.process_statement(s)?);
        }
        self.pop_scope();
        Ok(super::sem_tree::RoutineBody { statements })
    }

    fn process_statement(
        &mut self,
        ast: &ast::Statement,
    ) -> Result<super::sem_tree::Statement, SemanticError> {
        match ast {
            ast::Statement::Return(exprs) => {
                let mut expressions = vec![];
                let mut return_types = vec![];
                for e in exprs {
                    let exp = self.process_expression(e)?;
                    return_types.push(exp.typ.clone());
                    expressions.push(exp);
                }
                let mut want_types = vec![];
                if let Some(proc) = &self.cur_module {
                    let Abstraction::Proc { returns, .. } = proc;
                    {
                        for r in returns {
                            want_types.push(self.process_typespec(r)?);
                        }
                    }
                } else {
                    return Err(SemanticError::InvalidState);
                }
                if return_types != want_types {
                    return Err(SemanticError::TypeMismatch(
                        format!("{:?}", return_types),
                        format!("{:?}", want_types),
                    ));
                }
                Ok(Statement::Return(expressions))
            }
            ast::Statement::InitializeVariable { name, typ, exp } => {
                if self.in_scope(name) {
                    return Err(SemanticError::DuplicateSymbol(name.clone()));
                }
                let my_type = self.process_typespec(typ)?;
                let initializer: TypedExpression = self.process_expression(exp)?;
                self.add_to_current_scope(name.clone(), my_type.clone());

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

                self.new_scope();
                let then_body = self.process_body(then)?;
                self.pop_scope();

                self.new_scope();
                let else_body = else_.as_ref().map(|b| self.process_body(b)).transpose()?;
                self.pop_scope();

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
                    self.add_to_current_scope(v.clone(), self.process_typespec(typ)?);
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
            ast::Statement::Invocation { target, args } => {
                let mut new_args = vec![];
                for a in args {
                    new_args.push(self.process_expression(a)?);
                }
                // For now we only allow invocation of an identifier
                // TODO: Add support for other invocations
                if let ast::Primary::Identifier(name) = target {
                    self.invocations.push(name.clone());
                    Ok(super::sem_tree::Statement::Invocation {
                        target: Box::new(super::sem_tree::Primary::Identifier(name.clone())),
                        args: new_args,
                    })
                } else {
                    Err(SemanticError::Unsupported(
                        "invocation of a non-identifier target".to_owned(),
                    ))
                }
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
        &mut self,
        ast: &ast::Expression,
    ) -> Result<super::sem_tree::TypedExpression, SemanticError> {
        let exp = match ast {
            ast::Expression::UnaryExp { op, exp } => Expression::UnaryExp {
                op: *op,
                exp: Box::new(self.process_expression(exp)?),
            },
            ast::Expression::BinaryExp { op, left, right } => Expression::BinaryExp {
                op: *op,
                left: Box::new(self.process_expression(left)?),
                right: Box::new(self.process_expression(right)?),
            },
            ast::Expression::Primary(p) => match p {
                &ast::Primary::BoolLiteral(b) => {
                    Expression::Primary(super::sem_tree::Primary::BoolLiteral(b))
                }
                ast::Primary::IntLiteral(i) => {
                    Expression::Primary(super::sem_tree::Primary::IntLiteral(*i))
                }
                ast::Primary::RealLiteral(r) => {
                    Expression::Primary(super::sem_tree::Primary::RealLiteral(*r))
                }
                ast::Primary::CharLiteral(c) => {
                    Expression::Primary(super::sem_tree::Primary::CharLiteral(*c))
                }
                ast::Primary::StringLiteral(ref s) => {
                    Expression::Primary(super::sem_tree::Primary::StringLiteral(s.clone()))
                }
                ast::Primary::Nil => Expression::Primary(super::sem_tree::Primary::Nil),
                ast::Primary::Identifier(name) => {
                    if !self.in_scope(name) {
                        return Err(SemanticError::UndefinedSymbol(name.clone()));
                    }
                    Expression::Primary(super::sem_tree::Primary::Identifier(name.clone()))
                }
                ast::Primary::Invocation { target, args } => {
                    let mut new_args = vec![];
                    for a in args {
                        new_args.push(self.process_expression(a)?);
                    }
                    // For now we only allow invocation of an identifier
                    // TODO: Add support for other invocations
                    if let ast::Primary::Identifier(name) = &**target {
                        self.invocations.push(name.clone());
                        Expression::Primary(super::sem_tree::Primary::Invocation {
                            target: Box::new(super::sem_tree::Primary::Identifier(name.clone())),
                            args: new_args,
                        })
                    } else {
                        return Err(SemanticError::Unsupported(
                            "invocation of a non-identifier target".to_owned(),
                        ));
                    }
                }
                // Array constructors are not supported by semantic analysis yet.
                ast::Primary::ArrayConstructor { .. } => {
                    return Err(SemanticError::Unsupported(
                        "array constructors are not yet supported".to_owned(),
                    ))
                }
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
                super::sem_tree::Primary::CharLiteral(_) => super::sem_tree::TypeSpec::Char,
                super::sem_tree::Primary::StringLiteral(_) => super::sem_tree::TypeSpec::String,
                super::sem_tree::Primary::Nil => super::sem_tree::TypeSpec::Null,
                super::sem_tree::Primary::Identifier(name) => self
                    .get_type(name)
                    .ok_or(SemanticError::UndefinedSymbol(name.clone()))?
                    .clone(),
                super::sem_tree::Primary::Invocation { target, .. } => match &**target {
                    super::sem_tree::Primary::Identifier(name) => {
                        let proc = self
                            .lib
                            .get_proc(name)
                            .map_err(|_| SemanticError::UndefinedSymbol(name.clone()))?;
                        let Abstraction::Proc { returns, .. } = proc;
                        if !returns.is_empty() {
                            self.process_typespec(&returns[0])?
                        } else {
                            super::sem_tree::TypeSpec::Null
                        }
                    }
                    _ => {
                        return Err(SemanticError::Unsupported(
                            "invocation of a non-identifier target".to_owned(),
                        ))
                    }
                },
            },
            Expression::UnaryExp { exp, .. } => exp.typ.clone(),
            Expression::BinaryExp { op, left, right } => {
                // This is messy, but handle the implicit casting here
                if left.typ != right.typ {
                    return Err(SemanticError::TypeMismatch(
                        format!("{:?}", left.typ),
                        format!("{:?}", right.typ),
                    ));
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
            ast::TypeSpec::Bool => Ok(super::sem_tree::TypeSpec::Bool),
            ast::TypeSpec::Null => Ok(super::sem_tree::TypeSpec::Null),
            ast::TypeSpec::Char => Ok(super::sem_tree::TypeSpec::Char),
            ast::TypeSpec::String => Ok(super::sem_tree::TypeSpec::String),
            ast::TypeSpec::Array(t) => {
                let inner = self.process_typespec(t)?;
                Ok(super::sem_tree::TypeSpec::Array(Box::new(inner)))
            }
        }
    }
    fn process_declaration(&self, ast: &ast::Decl) -> Result<Decl, SemanticError> {
        Ok(Decl {
            names: ast.names.clone(),
            typ: self.process_typespec(&ast.typ)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::semantic::{library::Library, sem_tree::TypeSpec};

    use super::Analyzer;

    #[test]
    fn test_scoping() {
        let lib = Library::new();
        let mut a = Analyzer::new("test", &lib);

        a.new_scope();
        a.add_to_current_scope("one".to_owned(), TypeSpec::Int);
        a.new_scope();
        a.add_to_current_scope("two".to_owned(), TypeSpec::Bool);

        assert!(a.in_scope("one"));
        assert!(a.in_scope("two"));
        assert!(!a.in_scope("three"));

        assert_eq!(a.get_type("one"), Some(&TypeSpec::Int));
        assert_eq!(a.get_type("two"), Some(&TypeSpec::Bool));

        a.pop_scope();
        assert_eq!(a.get_type("one"), Some(&TypeSpec::Int));
        assert_eq!(a.get_type("two"), None);
    }
}
