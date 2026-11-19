//! Module to handle the de-sugaring phase of semantic analysis. This phase focuses on simplifying
//! the AST by removing syntactic sugar and replacing it with more explicit constructs. Some of these
//! (like a ** b-> foo$pow(a, b)) are defined in the language spec, while others (like array construction)
//! are defined by our standard library and useful there.
//!
//! # Array constructors
//!
//! An array constructor is an expression, so it desugars to the equivalent of nested calls rather
//! than a sequence of statements. `array[T]$[low: a, b]` becomes these built-in operations:
//!
//! ```text
//! constructor_addh(constructor_addh(array[T]$create(low), a), b)
//! ```
//!
//! which code generation emits as:
//!
//! ```text
//! CLU_RT_array_addh(CLU_RT_array_addh(CLU_RT_array_create(low, elem_size), a), b)
//! ```
//!
//! The appends are held in the tree as one flat `Primary::ChainedCall`, so a constructor with many
//! elements doesn't produce a tree as deep as its element count. The low bound is evaluated first,
//! then each element in source order. The low bound defaults to 1 when the source omits it.
//!
//! The runtime that defines these functions lives outside this compiler and is linked with the
//! object files at the final gcc/clang step. They are plain C symbols, called directly: they are
//! private to the compiler and runtime, and are not exports of a Native ABI v1 module. The
//! compiler expects these definitions:
//!
//! ```c
//! #include <stdint.h>
//!
//! /* Returns a new array with the given low bound and no elements. */
//! void *CLU_RT_array_create(int64_t low, int64_t elem_size);
//!
//! /* Appends element after the array's last element and returns array. */
//! void *CLU_RT_array_addh(void *array, uint64_t element);
//! ```
//!
//! `CLU_RT_array_addh` must return the same pointer it was given. Arrays are mutable objects with
//! identity, so growing an array must not change its address; a header that points to separately
//! allocated element storage satisfies this. Neither function has a way to report failure to its
//! caller, because signals are not implemented yet, so they must abort the program on an
//! allocation failure or if the array's high bound would overflow an `int64_t`.
//!
//! One pair of functions serves every element type, so `element` is always a 64-bit word.
//! `elem_size` is the number of low-order bytes of that word that hold the value, which is the
//! most the runtime needs to store per element:
//!
//! | CLU type        | `elem_size` | `element`                           |
//! |-----------------|-------------|-------------------------------------|
//! | `int`           | 8           | the value                           |
//! | `real`          | 8           | the IEEE 754 binary64 bits          |
//! | `bool`          | 1           | zero-extended 0 or 1                |
//! | `char`          | 1           | the zero-extended byte              |
//! | `null`          | 1           | zero-extended, and carries no value |
//! | `string`        | 8           | the pointer, as an integer          |
//! | `array[T]`      | 8           | the pointer, as an integer          |
//!
//! A constructor with no elements emits only the `CLU_RT_array_create` call.

use super::builtins::{ResolvedOp, ARRAY_CREATE, CONSTRUCTOR_ADDH};
use super::sem_tree::{Expression, Module, Primary, Statement, TypeSpec, TypedExpression};

/// The low bound of an array constructor that doesn't specify one.
const DEFAULT_LOW_BOUND: i64 = 1;

#[derive(Default)]
pub struct Desugar {}

impl Desugar {
    /// Create a new desugarer.
    pub fn new() -> Desugar {
        Desugar::default()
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
            Statement::While { condition, body } => Statement::While {
                condition: self.desugar_expression(condition),
                body: self.desugar_body(body),
            },
            Statement::Block(body) => Statement::Block(self.desugar_body(body)),
            Statement::Invocation { target, args } => Statement::Invocation {
                target: self.desugar_primary(target),
                args: args
                    .into_iter()
                    .map(|arg| self.desugar_expression(arg))
                    .collect(),
            },
            Statement::Decl { .. } | Statement::Break | Statement::Continue => statement,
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

    fn desugar_expression(&mut self, expr: TypedExpression) -> TypedExpression {
        let exp = match expr.exp {
            Expression::Primary(primary) => Expression::Primary(self.desugar_primary(primary)),
            Expression::UnaryExp { op, exp } => Expression::UnaryExp {
                op,
                exp: Box::new(self.desugar_expression(*exp)),
            },
            Expression::BinaryExp { op, left, right } => Expression::BinaryExp {
                op,
                left: Box::new(self.desugar_expression(*left)),
                right: Box::new(self.desugar_expression(*right)),
            },
            Expression::Cast { typ, exp } => Expression::Cast {
                typ,
                exp: Box::new(self.desugar_expression(*exp)),
            },
        };
        TypedExpression { exp, ..expr }
    }

    fn desugar_primary(&mut self, primary: Primary) -> Primary {
        match primary {
            Primary::Invocation { target, args } => Primary::Invocation {
                target: Box::new(self.desugar_primary(*target)),
                args: args
                    .into_iter()
                    .map(|arg| self.desugar_expression(arg))
                    .collect(),
            },
            Primary::BuiltinCall { op, args } => Primary::BuiltinCall {
                op,
                args: args
                    .into_iter()
                    .map(|arg| self.desugar_expression(arg))
                    .collect(),
            },
            Primary::ArrayConstructor {
                elem_type,
                low_bound,
                vals,
            } => self.desugar_array_constructor(elem_type, low_bound, vals),
            _ => primary,
        }
    }

    /// Rewrite an array constructor into the built-in calls described in the module docs.
    fn desugar_array_constructor(
        &mut self,
        elem_type: TypeSpec,
        low_bound: Option<Box<TypedExpression>>,
        vals: Vec<TypedExpression>,
    ) -> Primary {
        let low = match low_bound {
            Some(low) => self.desugar_expression(*low),
            None => int_literal(DEFAULT_LOW_BOUND),
        };
        let array_type = TypeSpec::Array(Box::new(elem_type));
        let create = Primary::BuiltinCall {
            op: array_op(&ARRAY_CREATE, &array_type),
            args: vec![low],
        };
        if vals.is_empty() {
            return create;
        }
        let rest = vals
            .into_iter()
            .map(|val| self.desugar_expression(val))
            .collect();
        Primary::ChainedCall {
            op: array_op(&CONSTRUCTOR_ADDH, &array_type),
            first: Box::new(TypedExpression {
                typ: array_type,
                exp: Expression::Primary(create),
            }),
            rest,
        }
    }
}

fn array_op(op: &'static super::builtins::Operation, array_type: &TypeSpec) -> ResolvedOp {
    ResolvedOp::new(op, array_type.clone()).expect("array operations apply to every array type")
}

fn int_literal(value: i64) -> TypedExpression {
    TypedExpression {
        typ: TypeSpec::Int,
        exp: Expression::Primary(Primary::IntLiteral(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::sem_tree::TopLevelItem;
    use crate::testing::utils::analyze_str;

    fn analyze(src: &str) -> Module {
        analyze_str(src).0.expect("source should analyze")
    }

    /// Returns the expression returned by the first statement of the module's first proc.
    fn returned_expression(module: &Module) -> &TypedExpression {
        let TopLevelItem::Procedure(proc) = &module.components[0];
        match &proc.body.statements[0] {
            Statement::Return(exprs) => &exprs[0],
            statement => panic!("expected a return statement, got {statement:?}"),
        }
    }

    fn int_array() -> TypeSpec {
        TypeSpec::Array(Box::new(TypeSpec::Int))
    }

    fn create(typ: &TypeSpec, low: i64) -> TypedExpression {
        TypedExpression {
            typ: typ.clone(),
            exp: Expression::Primary(Primary::BuiltinCall {
                op: array_op(&ARRAY_CREATE, typ),
                args: vec![int_literal(low)],
            }),
        }
    }

    #[test]
    fn constructor_becomes_a_flat_call_chain_in_element_order() {
        let module = analyze(
            "build = proc() returns (array[int])
                 return (array[int]$[5: 10, 20])
             end build",
        );

        let typ = int_array();
        let chain = TypedExpression {
            typ: typ.clone(),
            exp: Expression::Primary(Primary::ChainedCall {
                op: array_op(&CONSTRUCTOR_ADDH, &typ),
                first: Box::new(create(&typ, 5)),
                rest: vec![int_literal(10), int_literal(20)],
            }),
        };
        assert_eq!(returned_expression(&module), &chain);
    }

    #[test]
    fn omitted_low_bound_defaults_to_one() {
        let module = analyze(
            "build = proc() returns (array[int])
                 return (array[int]$[])
             end build",
        );

        assert_eq!(returned_expression(&module), &create(&int_array(), 1));
    }

    #[test]
    fn built_in_calls_keep_the_type_of_the_source_array() {
        let module = analyze(
            "build = proc() returns (array[bool])
                 return (array[bool]$[true])
             end build",
        );

        let bool_array = TypeSpec::Array(Box::new(TypeSpec::Bool));
        let Expression::Primary(Primary::ChainedCall { op, first, .. }) =
            &returned_expression(&module).exp
        else {
            panic!("expected a chained call");
        };
        assert_eq!(op.owner(), &bool_array);
        assert_eq!(first.typ, bool_array);
    }

    #[test]
    fn constructors_are_desugared_wherever_an_expression_can_appear() {
        let module = analyze(
            "size = proc(a: array[int]) returns (int)
                 return (0)
             end size
             use = proc(a: array[int])
             end use
             start_up = proc() returns (int)
                 v: array[int] := array[int]$[size(array[int]$[1]): 1]
                 v := array[int]$[size(array[int]$[7]) + size(array[int]$[8]): 1]
                 if size(array[int]$[2]) = -size(array[int]$[3]) then
                     use(array[int]$[4])
                 else
                     v := array[int]$[5]
                 end
                 begin
                     v := array[int]$[9]
                 end
                 return (size(array[int]$[6]))
             end start_up",
        );

        let tree = format!("{module:#?}");
        assert!(
            !tree.contains("ArrayConstructor"),
            "constructor left in tree: {tree}"
        );
    }
}
