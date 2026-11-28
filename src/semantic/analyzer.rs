//! Validate symbols and types while transforming parser AST modules into semantic trees.
//! The analyzer also collects external procedure prototypes and applies desugaring.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;

use crate::parser::ast;

use super::builtins::{self, ResolvedOp};
use super::const_eval::{self, ConstValue, EquateValue};
use super::desugar;
use super::error::SemanticError;
use super::library::{Abstraction, Library};
use super::sem_tree::{
    Decl, Expression, Module, OwnVar, Procedure, Statement, TopLevelItem, TypeSpec, TypedExpression,
};

/// A symbol bound in a lexical scope.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Binding {
    /// A formal parameter or local variable with its CLU type.
    Variable(TypeSpec),
    /// A name bound by an equate, which every use is replaced with.
    Constant { typ: TypeSpec, value: ConstValue },
    /// A name an equate binds to a type (CLU §8.3.1), usable wherever a type spec is.
    Type(TypeSpec),
    /// The current routine's own name (CLU §13). Bound so nested scopes cannot
    /// redeclare it, while remaining distinct from typed variables until routines can be used as
    /// values.
    Procedure,
}

impl From<EquateValue> for Binding {
    fn from(value: EquateValue) -> Self {
        match value {
            EquateValue::Constant(value) => Binding::Constant {
                typ: value.typ(),
                value,
            },
            EquateValue::Type(typ) => Binding::Type(typ),
        }
    }
}

#[derive(Debug)]
pub struct Analyzer<'lib> {
    module_name: String,
    lib: &'lib Library,
    cur_module: Option<&'lib Abstraction>,
    scope_list: Vec<HashMap<String, Binding>>,
    invocations: BTreeSet<String>,
    /// How many loops enclose the statement being analyzed; `break` and `continue` need at least
    /// one.
    loop_depth: usize,
    /// Names the current routine refers to in the library: the procedures it calls and the
    /// file equates it uses. CLU §8.1 forbids a routine from also using any of them as a local
    /// name. Lookups record file equates, and they only borrow the analyzer, so this is a
    /// `RefCell`.
    proc_external_refs: RefCell<HashSet<String>>,
    /// Names the current routine binds locally, in any of its scopes.
    proc_local_names: HashSet<String>,
}

impl<'lib> Analyzer<'lib> {
    /// Create a new analyzer for the named module, using the given library.
    pub fn new(name: &str, lib: &'lib Library) -> Self {
        Analyzer {
            module_name: name.to_owned(),
            lib,
            cur_module: None,
            scope_list: vec![HashMap::new()],
            invocations: BTreeSet::new(),
            loop_depth: 0,
            proc_external_refs: RefCell::new(HashSet::new()),
            proc_local_names: HashSet::new(),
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

    /// Run analysis in a nested scope, removing it even when analysis fails.
    fn with_scope<T>(
        &mut self,
        analyze: impl FnOnce(&mut Self) -> Result<T, SemanticError>,
    ) -> Result<T, SemanticError> {
        self.new_scope();
        let result = analyze(self);
        self.pop_scope();
        result
    }

    /// Get a mutable reference to the current scope.
    fn cur_scope(&mut self) -> &mut HashMap<String, Binding> {
        self.scope_list
            .last_mut()
            .expect("scope stack is never empty")
    }

    /// Add a variable and its type to the current scope.
    pub fn add_to_current_scope(&mut self, name: String, typ: super::sem_tree::TypeSpec) {
        self.cur_scope().insert(name, Binding::Variable(typ));
    }

    /// Returns `true` if the given name is bound in any scope.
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
        match self.lookup(name)? {
            Binding::Variable(typ) | Binding::Constant { typ, .. } => Some(typ),
            Binding::Type(_) | Binding::Procedure => None,
        }
    }

    /// Find the binding for a name, closest scope first, then among the file equates.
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
            Some(Binding::Constant { .. } | Binding::Type(_)) => {
                Err(SemanticError::AssignToConstant(name.to_owned()))
            }
            Some(Binding::Procedure) | None => Err(SemanticError::UndefinedSymbol(name.to_owned())),
        }
    }

    /// Record a name that the current routine binds, rejecting one that it also calls as an
    /// external procedure.
    fn declare_local(&mut self, name: &str) -> Result<(), SemanticError> {
        if self.proc_external_refs.borrow().contains(name) {
            return Err(SemanticError::DuplicateSymbol(name.to_owned()));
        }
        self.proc_local_names.insert(name.to_owned());
        Ok(())
    }

    /// Bind a local variable in the current scope.
    fn bind_variable(&mut self, name: &str, typ: TypeSpec) -> Result<(), SemanticError> {
        self.declare_local(name)?;
        self.add_to_current_scope(name.to_owned(), typ);
        Ok(())
    }

    /// Evaluate an equate group and bind its names in the current scope.
    fn process_equates(&mut self, equates: &[ast::SpannedEquate]) -> Result<(), SemanticError> {
        for equate in equates {
            if self.proc_external_refs.borrow().contains(&equate.node.name) {
                return Err(
                    SemanticError::DuplicateSymbol(equate.node.name.clone()).at(equate.span)
                );
            }
        }
        for (name, value) in const_eval::evaluate_equates(self, equates)? {
            self.proc_local_names.insert(name.clone());
            self.bind_equate(name, value);
        }
        Ok(())
    }

    /// Evaluate a module's equates and bind them in the current scope.
    fn process_module_equates(
        &mut self,
        equates: &[ast::SpannedEquate],
    ) -> Result<(), SemanticError> {
        for (name, value) in const_eval::evaluate_equates(self, equates)? {
            self.bind_equate(name, value);
        }
        Ok(())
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

    /// Resolve the types in each procedure's signature, in source order, in the procedure's own
    /// scope. Signatures are resolved once, here, so that a caller in another module never
    /// resolves them against its own equates.
    pub(super) fn resolve_signatures(
        ast: &ast::Module,
        lib: &Library,
    ) -> Result<Vec<Signature>, SemanticError> {
        let mut analyzer = Analyzer::new("", lib);
        analyzer.process_module_scope(ast)?;
        let mut signatures = Vec::with_capacity(ast.components.len());
        for item in &ast.components {
            let ast::TopLevelItem::Procedure(procedure) = &item.node;
            let signature = analyzer
                .in_procedure(procedure, |_, heading| {
                    Ok(Signature {
                        args: heading
                            .args
                            .iter()
                            .flat_map(|decl| decl.names.iter().map(|_| decl.typ.clone()))
                            .collect(),
                        returns: heading.returns,
                    })
                })
                .map_err(|error| error.at(item.span))?;
            signatures.push(signature);
        }
        Ok(signatures)
    }

    /// Analyze a parsed module, performing type checking and producing a semantic tree.
    pub fn analyze(&mut self, ast: &ast::Module) -> Result<Module, SemanticError> {
        let module = self.process_module(ast);
        self.invocations.clear();
        // Module equates can record file equates outside any routine.
        self.proc_external_refs.get_mut().clear();
        let module = module?;
        let mut desugar = desugar::Desugar::new();
        Ok(desugar.desugar_module(module))
    }

    /// Bind a module's equates, and check that no procedure has the name of one.
    fn process_module_scope(&mut self, ast: &ast::Module) -> Result<(), SemanticError> {
        self.process_module_equates(&ast.equates)?;
        for item in &ast.components {
            let ast::TopLevelItem::Procedure(p) = &item.node;
            if self.cur_scope().contains_key(&p.name) {
                return Err(SemanticError::DuplicateSymbol(p.name.clone()).at(item.span));
            }
        }
        Ok(())
    }

    /// Process a module's components, collecting prototypes for external procedures.
    fn process_module(&mut self, ast: &ast::Module) -> Result<Module, SemanticError> {
        self.with_scope(|analyzer| {
            analyzer.process_module_scope(ast)?;
            let mut tli_list = vec![];
            for item in &ast.components {
                let processed_item = analyzer
                    .process_top_level(&item.node)
                    .map_err(|error| error.at(item.span))?;
                tli_list.push(processed_item);
            }
            let protos = analyzer.process_prototypes()?;
            let extern_protos: Vec<_> = protos
                .iter()
                .filter(|p| {
                    // A prototype with no recorded definition module (e.g. a native/FFI proc) is
                    // treated as external, since it isn't defined in this module either way.
                    analyzer
                        .lib
                        .get_definition_module(&p.name)
                        .is_none_or(|m| m != analyzer.module_name)
                })
                .cloned()
                .collect();
            Ok(Module {
                components: tli_list,
                external_prototypes: extern_protos,
            })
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
                    .map_err(|_| SemanticError::UndefinedSymbol(p.name.clone()))?;
                let prev_module = self.cur_module.replace(my_mod);
                let result = self.in_procedure(p, |analyzer, heading| {
                    Ok(Procedure {
                        name: p.name.clone(),
                        arg_list: heading.args,
                        returns: heading.returns,
                        body: analyzer.process_routine_body(&p.body)?,
                    })
                });
                self.cur_module = prev_module;
                Ok(TopLevelItem::Procedure(result?))
            }
        }
    }

    fn process_prototypes(&mut self) -> Result<Vec<super::sem_tree::Prototype>, SemanticError> {
        let mut protos = vec![];
        for name in &self.invocations {
            let proc = self
                .lib
                .get_proc(name)
                .map_err(|_| SemanticError::UndefinedSymbol(name.clone()))?;
            let Abstraction::Proc { args, returns, .. } = proc;
            protos.push(super::sem_tree::Prototype {
                name: name.clone(),
                args: args.clone(),
                returns: returns.clone(),
            });
        }
        Ok(protos)
    }
    /// Run `analyze` in the scope of procedure `ast`, with its heading resolved. The procedure's
    /// name is bound in a scope of its own, and the heading and routine body form one scoping
    /// unit (CLU §8.1), so the body's equates can name the heading's types.
    fn in_procedure<T>(
        &mut self,
        ast: &ast::Procedure,
        analyze: impl FnOnce(&mut Self, Heading) -> Result<T, SemanticError>,
    ) -> Result<T, SemanticError> {
        // The module's equates belong to the procedure's module (CLU §12), so their external
        // references start the procedure's.
        let outer_external_refs = self.proc_external_refs.borrow().clone();
        let outer_local_names = std::mem::take(&mut self.proc_local_names);
        let result = self.with_scope(|analyzer| {
            analyzer
                .cur_scope()
                .insert(ast.name.clone(), Binding::Procedure);
            analyzer.with_scope(|analyzer| {
                let heading = analyzer.process_heading(ast)?;
                analyze(analyzer, heading)
            })
        });
        let result = result.and_then(|value| self.check_external_refs().map(|()| value));
        *self.proc_external_refs.get_mut() = outer_external_refs;
        self.proc_local_names = outer_local_names;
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

    /// Bind a procedure's formals and routine-body equates, and resolve its heading's types.
    fn process_heading(&mut self, ast: &ast::Procedure) -> Result<Heading, SemanticError> {
        // The equates may name the formals' types, so they're bound first. They can't use the
        // formals, but must see them to report that, so each formal is bound with a placeholder
        // type until its own type is resolved.
        for decl in &ast.arg_list {
            for name in &decl.names {
                if self.in_scope(name) {
                    return Err(SemanticError::DuplicateSymbol(name.clone()));
                }
                self.bind_variable(name, TypeSpec::Null)?;
            }
        }
        self.process_equates(&ast.body.equates)?;
        let mut args = Vec::with_capacity(ast.arg_list.len());
        for decl in &ast.arg_list {
            let decl = self.process_declaration(decl)?;
            for name in &decl.names {
                self.add_to_current_scope(name.clone(), decl.typ.clone());
            }
            args.push(decl);
        }
        let returns = ast
            .returns
            .iter()
            .map(|typ| self.process_typespec(typ))
            .collect::<Result<_, _>>()?;
        Ok(Heading { args, returns })
    }

    /// Analyze a routine body's own variables and statements. Its equates are bound with the
    /// heading.
    fn process_routine_body(
        &mut self,
        ast: &ast::RoutineBody,
    ) -> Result<super::sem_tree::RoutineBody, SemanticError> {
        self.with_scope(|analyzer| {
            let mut own_vars = vec![];
            for own_var in &ast.own_vars {
                own_vars.push(
                    analyzer
                        .process_own_var(&own_var.node)
                        .map_err(|error| error.at(own_var.span))?,
                );
            }
            let mut statements = vec![];
            for s in &ast.statements {
                statements.push(
                    analyzer
                        .process_statement(&s.node)
                        .map_err(|error| error.at(s.span))?,
                );
            }
            Ok(super::sem_tree::RoutineBody {
                own_vars,
                statements,
            })
        })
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

    fn process_statement(
        &mut self,
        ast: &ast::Statement,
    ) -> Result<super::sem_tree::Statement, SemanticError> {
        match ast {
            ast::Statement::Return(exprs) => {
                let Some(Abstraction::Proc { returns, .. }) = self.cur_module else {
                    return Err(SemanticError::InvalidState);
                };
                if exprs.len() != returns.len() {
                    return Err(SemanticError::ReturnCountMismatch {
                        expected: returns.len(),
                        got: exprs.len(),
                    });
                }
                let mut expressions = vec![];
                for (exp, want) in exprs.iter().zip(returns) {
                    expressions.push(self.process_expression_of_type(exp, want)?);
                }
                Ok(Statement::Return(expressions))
            }
            ast::Statement::InitializeVariable { name, typ, exp } => {
                if self.in_scope(name) {
                    return Err(SemanticError::DuplicateSymbol(name.clone()));
                }
                let my_type = self.process_typespec(typ)?;
                let initializer: TypedExpression = self.process_expression(exp)?;

                if initializer.typ != my_type {
                    return Err(SemanticError::TypeMismatch(
                        format!("{:?}", initializer.typ),
                        format!("{:?}", my_type),
                    ));
                }

                self.bind_variable(name, my_type.clone())?;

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

                let then_body = self.with_scope(|analyzer| analyzer.process_body(then))?;
                let else_body = self.with_scope(|analyzer| {
                    else_.as_ref().map(|b| analyzer.process_body(b)).transpose()
                })?;

                Ok(Statement::If {
                    condition: cond,
                    then: then_body,
                    else_: else_body,
                })
            }
            ast::Statement::While { condition, body } => {
                let cond = self.process_expression(condition)?;

                if cond.typ != TypeSpec::Bool {
                    return Err(SemanticError::TypeMismatch(
                        format!("{:?}", cond.typ),
                        "Bool".to_string(),
                    ));
                }

                self.loop_depth += 1;
                let body = self.with_scope(|analyzer| analyzer.process_body(body));
                self.loop_depth -= 1;
                let body = body?;

                Ok(Statement::While {
                    condition: cond,
                    body,
                })
            }
            ast::Statement::Break if self.loop_depth > 0 => Ok(Statement::Break),
            ast::Statement::Continue if self.loop_depth > 0 => Ok(Statement::Continue),
            ast::Statement::Break => Err(SemanticError::OutsideLoop("break".to_owned())),
            ast::Statement::Continue => Err(SemanticError::OutsideLoop("continue".to_owned())),
            ast::Statement::Block(body) => Ok(Statement::Block(
                self.with_scope(|analyzer| analyzer.process_body(body))?,
            )),
            ast::Statement::Decl { vars, typ } => {
                let my_type = self.process_typespec(typ)?;
                for v in vars {
                    if self.in_scope(v) {
                        return Err(SemanticError::DuplicateSymbol(v.clone()));
                    }
                    self.bind_variable(v, my_type.clone())?;
                }
                Ok(Statement::Decl {
                    vars: vars.clone(),
                    typ: my_type,
                })
            }
            ast::Statement::Assign { name, exp } => {
                let my_type = self.resolve_assignable_var(name)?;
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
            ast::Statement::ElementUpdate {
                target,
                index,
                value,
            } => {
                let target = self.process_primary(target)?;
                let op = resolve_operation(&target.typ, "store", &[])?;
                check_argument_count(format_args!("{:?}", op.op()), 3, op.args().len())?;
                check_expression_type(&target.typ, &op.args()[0])?;
                let index = self.process_expression_of_type(index, &op.args()[1])?;
                let value = self.process_expression_of_type(value, &op.args()[2])?;
                Ok(Statement::BuiltinCall {
                    op,
                    args: vec![target, index, value],
                })
            }
            ast::Statement::MultiAssign { names, exps } => {
                // Check arity before resolving targets or evaluating expressions, matching `Return`
                // and `process_call_arguments`.
                check_assignment_count(names.len(), exps.len())?;
                let target_types = self.resolve_assignment_targets(names)?;
                let mut expressions = Vec::with_capacity(exps.len());
                for (exp, want) in exps.iter().zip(&target_types) {
                    expressions.push(self.process_expression_of_type(exp, want)?);
                }
                Ok(Statement::MultiAssign {
                    names: names.clone(),
                    exps: expressions,
                })
            }
            ast::Statement::MultiAssignInvocation {
                names,
                target,
                args,
            } => {
                let (assign, returns) = self.process_multi_assign_call(names, target, args)?;
                let target_types = self.resolve_assignment_targets(names)?;
                check_result_types(&target_types, &returns)?;
                Ok(assign)
            }
            ast::Statement::DeclInitInvocation {
                decls,
                target,
                args,
            } => {
                let mut seen = HashSet::new();
                let mut vars = vec![];
                for decl in decls {
                    for name in &decl.names {
                        if self.in_scope(name) || !seen.insert(name.as_str()) {
                            return Err(SemanticError::DuplicateSymbol(name.clone()));
                        }
                    }
                    let typ = self.process_typespec(&decl.typ)?;
                    vars.extend(decl.names.iter().map(|name| (name.clone(), typ.clone())));
                }
                // Like a single-variable initialization, the invocation can't refer to the
                // variables it initializes.
                let names: Vec<String> = vars.iter().map(|(name, _)| name.clone()).collect();
                let (assign, returns) = self.process_multi_assign_call(&names, target, args)?;
                let var_types: Vec<TypeSpec> = vars.iter().map(|(_, typ)| typ.clone()).collect();
                check_result_types(&var_types, &returns)?;
                for (name, typ) in &vars {
                    self.bind_variable(name, typ.clone())?;
                }
                Ok(Statement::DeclInit {
                    vars,
                    assign: Box::new(assign),
                })
            }
            ast::Statement::Invocation {
                target:
                    ast::Primary::TypeOperation {
                        typ,
                        name,
                        parameters,
                    },
                args,
            } => {
                let (op, args) = self.process_builtin_call(typ, name, parameters, args)?;
                Ok(Statement::BuiltinCall { op, args })
            }
            ast::Statement::Invocation { target, args } => {
                let (target, args, _) = self.process_proc_call(target, args)?;
                Ok(Statement::Invocation { target, args })
            }
        }
    }

    fn process_body(&mut self, ast: &ast::Body) -> Result<super::sem_tree::Body, SemanticError> {
        self.process_equates(&ast.equates)?;
        let mut statements = vec![];
        for s in &ast.statements {
            statements.push(
                self.process_statement(&s.node)
                    .map_err(|error| error.at(s.span))?,
            );
        }
        Ok(super::sem_tree::Body { statements })
    }

    fn process_expression(
        &mut self,
        ast: &ast::SpannedExpression,
    ) -> Result<super::sem_tree::TypedExpression, SemanticError> {
        self.process_expression_node(&ast.node)
            .map_err(|error| error.at(ast.span))
    }

    fn process_expression_node(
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
            ast::Expression::Primary(primary) => return self.process_primary(primary),
        };
        self.add_type_to_expression(exp)
    }

    fn process_primary(
        &mut self,
        primary: &ast::Primary,
    ) -> Result<TypedExpression, SemanticError> {
        let exp = match primary {
            &ast::Primary::BoolLiteral(b) => {
                Expression::Primary(super::sem_tree::Primary::BoolLiteral(b))
            }
            ast::Primary::IntLiteral(i) => {
                Expression::Primary(super::sem_tree::Primary::IntLiteral(*i))
            }
            ast::Primary::RealLiteral(r) => {
                Expression::Primary(super::sem_tree::Primary::RealLiteral(r.value))
            }
            ast::Primary::CharLiteral(c) => {
                Expression::Primary(super::sem_tree::Primary::CharLiteral(*c))
            }
            ast::Primary::StringLiteral(ref s) => {
                Expression::Primary(super::sem_tree::Primary::StringLiteral(s.clone()))
            }
            ast::Primary::Nil => Expression::Primary(super::sem_tree::Primary::Nil),
            ast::Primary::Identifier(name) => match self.lookup(name) {
                Some(Binding::Variable(_)) => {
                    Expression::Primary(super::sem_tree::Primary::Identifier(name.clone()))
                }
                Some(Binding::Constant { value, .. }) => Expression::Primary(value.to_primary()),
                Some(Binding::Type(_)) => return Err(SemanticError::NotAValue(name.clone())),
                None if name == "stream" => return Err(SemanticError::NotAValue(name.clone())),
                Some(Binding::Procedure) | None => {
                    return Err(SemanticError::UndefinedSymbol(name.clone()))
                }
            },
            ast::Primary::Invocation { target, args } => {
                if let ast::Primary::TypeOperation {
                    typ,
                    name,
                    parameters,
                } = &**target
                {
                    let (op, args) = self.process_builtin_call(typ, name, parameters, args)?;
                    return self.add_type_to_expression(Expression::Primary(
                        super::sem_tree::Primary::BuiltinCall { op, args },
                    ));
                }
                let (target, args, _) = self.process_proc_call(target, args)?;
                Expression::Primary(super::sem_tree::Primary::Invocation {
                    target: Box::new(target),
                    args,
                })
            }
            ast::Primary::Index { target, index } => {
                let target = self.process_primary(target)?;
                let op = resolve_operation(&target.typ, "fetch", &[])?;
                check_argument_count(format_args!("{:?}", op.op()), 2, op.args().len())?;
                check_expression_type(&target.typ, &op.args()[0])?;
                let index = self.process_expression_of_type(index, &op.args()[1])?;
                Expression::Primary(super::sem_tree::Primary::BuiltinCall {
                    op,
                    args: vec![target, index],
                })
            }
            ast::Primary::ArrayConstructor {
                typ,
                low_bound,
                vals,
            } => Expression::Primary(self.process_array_constructor(
                typ,
                low_bound.as_deref(),
                vals,
            )?),
            ast::Primary::TypeOperation {
                typ,
                name,
                parameters,
            } => {
                self.resolve_type_operation(typ, name, parameters)?;
                return Err(SemanticError::Unsupported(
                    "a type operation used as a value".to_owned(),
                ));
            }
        };
        self.add_type_to_expression(exp)
    }

    /// Check an array constructor. The type must name an array type, the low bound must be an
    /// int, and every element must have the array's element type.
    fn process_array_constructor(
        &mut self,
        typ: &ast::TypeSpec,
        low_bound: Option<&ast::SpannedExpression>,
        vals: &[ast::SpannedExpression],
    ) -> Result<super::sem_tree::Primary, SemanticError> {
        let resolved = self.process_typespec(typ)?;
        let TypeSpec::Array(elem_type) = resolved else {
            return Err(SemanticError::TypeMismatch(
                format!("{resolved:?}"),
                "Array".to_string(),
            ));
        };
        let low_bound = low_bound
            .map(|low| self.process_expression_of_type(low, &TypeSpec::Int))
            .transpose()?
            .map(Box::new);
        let vals = vals
            .iter()
            .map(|val| self.process_expression_of_type(val, &elem_type))
            .collect::<Result<_, _>>()?;
        Ok(super::sem_tree::Primary::ArrayConstructor {
            elem_type: *elem_type,
            low_bound,
            vals,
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

    /// Check an invocation whose results are assigned to `names`, returning the assignment and
    /// the invocation's result types.
    fn process_multi_assign_call(
        &mut self,
        names: &[String],
        target: &ast::Primary,
        args: &[ast::SpannedExpression],
    ) -> Result<(Statement, Vec<TypeSpec>), SemanticError> {
        if let ast::Primary::TypeOperation {
            typ,
            name,
            parameters,
        } = target
        {
            let (op, args) = self.process_builtin_call(typ, name, parameters, args)?;
            check_assignment_count(names.len(), op.returns().len())?;
            let returns = op.returns().to_vec();
            let assign = Statement::MultiAssignBuiltinCall {
                names: names.to_vec(),
                op,
                args,
            };
            return Ok((assign, returns));
        }
        let (target, args, returns) = self.process_proc_call(target, args)?;
        check_assignment_count(names.len(), returns.len())?;
        let returns = returns.to_vec();
        let assign = Statement::MultiAssignInvocation {
            names: names.to_vec(),
            target,
            args,
        };
        Ok((assign, returns))
    }

    fn process_proc_call(
        &mut self,
        target: &ast::Primary,
        args: &[ast::SpannedExpression],
    ) -> Result<
        (
            super::sem_tree::Primary,
            Vec<TypedExpression>,
            &'lib [TypeSpec],
        ),
        SemanticError,
    > {
        let ast::Primary::Identifier(name) = target else {
            return Err(SemanticError::Unsupported(
                "invocation of a non-identifier target".to_owned(),
            ));
        };
        // A local name hides any procedure of the same name, so the call can't reach it.
        let binding = self.lookup(name);
        if let Some(Binding::Constant { .. } | Binding::Type(_) | Binding::Variable(_)) = binding {
            return Err(SemanticError::NotCallable(name.clone()));
        }
        let is_external = binding.is_none();
        let Abstraction::Proc {
            args: formals,
            returns,
            ..
        } = self
            .lib
            .get_proc(name)
            .map_err(|_| SemanticError::UndefinedSymbol(name.clone()))?;
        if is_external {
            if self.proc_local_names.contains(name) {
                return Err(SemanticError::DuplicateSymbol(name.clone()));
            }
            self.proc_external_refs.get_mut().insert(name.clone());
        }
        let args = self.process_call_arguments(name, args, formals)?;
        self.invocations.insert(name.clone());
        Ok((
            super::sem_tree::Primary::Identifier(name.clone()),
            args,
            returns,
        ))
    }

    /// Resolve `typ$name` and check the arguments of a call to it.
    fn process_builtin_call(
        &mut self,
        typ: &ast::TypeSpec,
        name: &str,
        parameters: &[ast::Constant],
        args: &[ast::SpannedExpression],
    ) -> Result<(ResolvedOp, Vec<TypedExpression>), SemanticError> {
        let op = self.resolve_type_operation(typ, name, parameters)?;
        let args = self.process_call_arguments(format_args!("{:?}", op.op()), args, op.args())?;
        Ok((op, args))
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

    /// Find the built-in operation that `typ$name` names.
    fn resolve_type_operation(
        &self,
        typ: &ast::TypeSpec,
        name: &str,
        parameters: &[ast::Constant],
    ) -> Result<ResolvedOp, SemanticError> {
        resolve_operation(&self.process_typespec(typ)?, name, parameters)
    }

    /// Resolve a type spec in the current scope.
    fn process_typespec(&self, ast: &ast::TypeSpec) -> Result<TypeSpec, SemanticError> {
        TypeSpec::resolve(ast, &|name| self.named_type(name))
    }

    /// Resolve a name used as a type spec. `stream` is the library's stream type unless a local
    /// name hides it.
    pub(super) fn named_type(&self, name: &str) -> Result<TypeSpec, SemanticError> {
        match self.lookup(name) {
            Some(Binding::Type(typ)) => Ok(typ.clone()),
            Some(_) => Err(SemanticError::NotAType(name.to_owned())),
            None if name == "stream" => Ok(TypeSpec::Stream),
            None => Err(SemanticError::UndefinedSymbol(name.to_owned())),
        }
    }

    /// Process an expression that must have the given type.
    fn process_expression_of_type(
        &mut self,
        ast: &ast::SpannedExpression,
        want: &TypeSpec,
    ) -> Result<TypedExpression, SemanticError> {
        let exp = self.process_expression(ast)?;
        check_expression_type(&exp.typ, want).map_err(|error| error.at(ast.span))?;
        Ok(exp)
    }

    fn add_type_to_expression(&self, exp: Expression) -> Result<TypedExpression, SemanticError> {
        let typ = match &exp {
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
                        let [result] = returns.as_slice() else {
                            return Err(SemanticError::CallNotSingleValued {
                                name: name.clone(),
                                results: returns.len(),
                            });
                        };
                        result.clone()
                    }
                    _ => {
                        return Err(SemanticError::Unsupported(
                            "invocation of a non-identifier target".to_owned(),
                        ))
                    }
                },
                super::sem_tree::Primary::BuiltinCall { op, .. } => {
                    let [result] = op.returns() else {
                        return Err(SemanticError::CallNotSingleValued {
                            name: format!("{:?}", op.op()),
                            results: op.returns().len(),
                        });
                    };
                    result.clone()
                }
                super::sem_tree::Primary::ChainedCall { first, .. } => first.typ.clone(),
                super::sem_tree::Primary::ArrayConstructor { elem_type, .. } => {
                    TypeSpec::Array(Box::new(elem_type.clone()))
                }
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
        Ok(TypedExpression { typ, exp })
    }

    fn process_declaration(&self, ast: &ast::Decl) -> Result<Decl, SemanticError> {
        Ok(Decl {
            names: ast.names.clone(),
            typ: self.process_typespec(&ast.typ)?,
        })
    }
}

/// A procedure's formal declarations and result types, resolved in its scope.
struct Heading {
    args: Vec<Decl>,
    returns: Vec<TypeSpec>,
}

/// The resolved argument and result types of a procedure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub args: Vec<TypeSpec>,
    pub returns: Vec<TypeSpec>,
}

/// Find the built-in operation `name` of the resolved type `owner`.
pub(super) fn resolve_operation(
    owner: &TypeSpec,
    name: &str,
    parameters: &[ast::Constant],
) -> Result<ResolvedOp, SemanticError> {
    let op = builtins::lookup(owner, name).ok_or_else(|| SemanticError::UnknownOperation {
        typ: format!("{owner:?}"),
        name: name.to_owned(),
    })?;
    if !parameters.is_empty() {
        return Err(SemanticError::OperationTakesNoParameters {
            typ: format!("{owner:?}"),
            name: name.to_owned(),
        });
    }
    Ok(op)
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

pub(super) fn check_expression_type(got: &TypeSpec, want: &TypeSpec) -> Result<(), SemanticError> {
    if got != want {
        return Err(SemanticError::TypeMismatch(
            format!("{got:?}"),
            format!("{want:?}"),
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

/// Check each invocation result type against the type of the variable that receives it.
fn check_result_types(want: &[TypeSpec], got: &[TypeSpec]) -> Result<(), SemanticError> {
    for (want, got) in want.iter().zip(got) {
        if got != want {
            return Err(SemanticError::TypeMismatch(
                format!("{got:?}"),
                format!("{want:?}"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::semantic::{error::SemanticError, library::Library, sem_tree::TypeSpec};
    use crate::testing::utils::parse_str;

    use super::Analyzer;

    #[test]
    fn failed_analysis_restores_loop_depth_and_scopes() {
        let missing = SemanticError::UndefinedSymbol("missing".to_owned());
        let duplicate = SemanticError::DuplicateSymbol("local".to_owned());
        let assign_to_constant = SemanticError::AssignToConstant("limit".to_owned());
        let zero_divide =
            SemanticError::ConstantEvaluation("int$div signals zero_divide".to_owned());
        let cyclic = SemanticError::CyclicEquate("limit".to_owned());
        let duplicate_limit = SemanticError::DuplicateSymbol("limit".to_owned());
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
        ] {
            let failed = parse_str(&format!(
                "start_up = proc(arg: int) local: int := 0 {body} end start_up"
            ));
            let valid = parse_str("start_up = proc(arg: int) local: int := 0 end start_up");
            let mut lib = Library::new();
            lib.process_module("test", &failed).unwrap();
            let mut analyzer = Analyzer::new("test", &lib);
            analyzer.add_to_current_scope("existing".to_owned(), TypeSpec::Bool);

            assert_eq!(&analyzer.analyze(&failed).unwrap_err(), expected);
            assert_eq!(analyzer.loop_depth, 0);
            assert_eq!(analyzer.scope_list.len(), 1);
            assert!(!analyzer.in_scope("arg"));
            assert!(!analyzer.in_scope("local"));
            assert!(!analyzer.in_scope("block_local"));
            assert!(!analyzer.in_scope("first"));
            assert!(!analyzer.in_scope("limit"));
            assert_eq!(analyzer.get_type("existing"), Some(&TypeSpec::Bool));

            for keyword in ["break", "continue"] {
                let outside =
                    parse_str(&format!("start_up = proc(arg: int) {keyword} end start_up"));
                assert_eq!(
                    analyzer.analyze(&outside).unwrap_err(),
                    SemanticError::OutsideLoop(keyword.to_owned())
                );
                assert_eq!(analyzer.scope_list.len(), 1);
            }
            analyzer.analyze(&valid).unwrap();
            analyzer.analyze(&valid).unwrap();
            assert_eq!(analyzer.scope_list.len(), 1);
        }
    }

    #[test]
    fn duplicate_formal_parameter_restores_scopes() {
        let valid = parse_str("start_up = proc(first: int, second: bool) end start_up");
        let mut lib = Library::new();
        lib.process_module("test", &valid).unwrap();
        let mut analyzer = Analyzer::new("test", &lib);
        analyzer.add_to_current_scope("existing".to_owned(), TypeSpec::Bool);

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
            assert!(analyzer.cur_module.is_none());
            assert!(!analyzer.in_scope("start_up"));
            assert!(!analyzer.in_scope("first"));
            assert!(!analyzer.in_scope("second"));
            assert_eq!(analyzer.get_type("existing"), Some(&TypeSpec::Bool));
            analyzer.analyze(&valid).unwrap();
            assert_eq!(analyzer.scope_list.len(), 1);
            assert!(analyzer.cur_module.is_none());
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
            assert!(analyzer.invocations.is_empty());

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
        analyzer.add_to_current_scope("existing".to_owned(), TypeSpec::Bool);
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
            assert!(analyzer.cur_module.is_none());
            assert!(analyzer.invocations.is_empty());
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
