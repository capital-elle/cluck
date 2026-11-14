//! Module to handle the de-sugaring phase of semantic analysis. This phase focuses on simplifying
//! the AST by removing syntactic sugar and replacing it with more explicit constructs. Some of these
//! (like a ** b-> foo$pow(a, b)) are defined in the language spec, while others (like array construction)
//! are defined by our standard library and useful there.
//!
//! # Array constructors
//!
//! An array constructor is an expression, so it desugars to the equivalent of nested calls rather
//! than a sequence of statements. `array[T]$[low: a, b]` becomes:
//!
//! ```text
//! CLU_RT_array_addh(CLU_RT_array_addh(CLU_RT_array_create(low, elem_size), a), b)
//! ```
//!
//! The appends are held in the tree as one flat `Primary::ChainedCall`, so a constructor with many
//! elements doesn't produce a tree as deep as its element count. The low bound is evaluated first,
//! then each element in source order. The low bound defaults to 1 when the source omits it.
//!
//! The runtime symbols contain uppercase letters, which guarantees that they can't collide with a
//! CLU proc: the lexer lowercases every identifier, so no CLU name can produce those symbols.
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

use super::sem_tree::{
    Expression, Module, Primary, Prototype, Statement, TypeSpec, TypedExpression,
};

// These names must keep an uppercase letter. See the module docs.
/// Runtime function that creates an empty array.
const ARRAY_CREATE: &str = "CLU_RT_array_create";
/// Runtime function that appends an element to an array.
const ARRAY_ADDH: &str = "CLU_RT_array_addh";

/// The low bound of an array constructor that doesn't specify one.
const DEFAULT_LOW_BOUND: i64 = 1;

#[derive(Default)]
pub struct Desugar {
    /// Prototypes of the runtime functions used by the desugared code, in order of first use.
    protos_used: Vec<Prototype>,
}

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
        let mut external_prototypes = module.external_prototypes;
        external_prototypes.append(&mut self.protos_used);
        Module {
            components,
            external_prototypes,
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
            Expression::RuntimeWord(exp) => {
                Expression::RuntimeWord(Box::new(self.desugar_expression(*exp)))
            }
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
            Primary::ArrayConstructor {
                elem_type,
                low_bound,
                vals,
            } => self.desugar_array_constructor(elem_type, low_bound, vals),
            _ => primary,
        }
    }

    /// Rewrite an array constructor into the runtime calls described in the module docs.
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
        let size = int_literal(element_size(&elem_type));
        self.use_runtime_proc(ARRAY_CREATE, vec![TypeSpec::Int, TypeSpec::Int]);
        let create = runtime_call(ARRAY_CREATE, vec![low, size]);
        if vals.is_empty() {
            return create;
        }
        self.use_runtime_proc(ARRAY_ADDH, vec![runtime_array_type(), TypeSpec::Int]);
        let rest = vals
            .into_iter()
            .map(|val| TypedExpression {
                typ: TypeSpec::Int,
                exp: Expression::RuntimeWord(Box::new(self.desugar_expression(val))),
            })
            .collect();
        Primary::ChainedCall {
            target: ARRAY_ADDH.to_owned(),
            first: Box::new(TypedExpression {
                typ: TypeSpec::Array(Box::new(elem_type)),
                exp: Expression::Primary(create),
            }),
            rest,
        }
    }

    /// Record that the desugared code calls a runtime function returning an array, so that it is
    /// declared once in the module no matter how many calls there are.
    fn use_runtime_proc(&mut self, name: &str, args: Vec<TypeSpec>) {
        if self.protos_used.iter().all(|proto| proto.name != name) {
            self.protos_used.push(Prototype {
                name: name.to_owned(),
                args,
                returns: vec![runtime_array_type()],
            });
        }
    }
}

/// The array type used in runtime prototypes. One runtime function serves every array type, and
/// codegen lowers them all to the same opaque pointer, so `Array(Int)` stands in for all of them.
fn runtime_array_type() -> TypeSpec {
    TypeSpec::Array(Box::new(TypeSpec::Int))
}

/// The `elem_size` passed to the runtime for an element type. See the table in the module docs.
fn element_size(elem_type: &TypeSpec) -> i64 {
    match elem_type {
        TypeSpec::Null | TypeSpec::Bool | TypeSpec::Char => 1,
        TypeSpec::Int | TypeSpec::Real | TypeSpec::String | TypeSpec::Array(_) => 8,
    }
}

fn int_literal(value: i64) -> TypedExpression {
    TypedExpression {
        typ: TypeSpec::Int,
        exp: Expression::Primary(Primary::IntLiteral(value)),
    }
}

fn runtime_call(name: &str, args: Vec<TypedExpression>) -> Primary {
    Primary::Invocation {
        target: Box::new(Primary::Identifier(name.to_owned())),
        args,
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

    fn word(value: i64) -> TypedExpression {
        TypedExpression {
            typ: TypeSpec::Int,
            exp: Expression::RuntimeWord(Box::new(int_literal(value))),
        }
    }

    fn call(typ: &TypeSpec, name: &str, args: Vec<TypedExpression>) -> TypedExpression {
        TypedExpression {
            typ: typ.clone(),
            exp: Expression::Primary(runtime_call(name, args)),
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
        let create = call(&typ, ARRAY_CREATE, vec![int_literal(5), int_literal(8)]);
        let chain = TypedExpression {
            typ,
            exp: Expression::Primary(Primary::ChainedCall {
                target: ARRAY_ADDH.to_owned(),
                first: Box::new(create),
                rest: vec![word(10), word(20)],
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

        let create = call(
            &int_array(),
            ARRAY_CREATE,
            vec![int_literal(1), int_literal(8)],
        );
        assert_eq!(returned_expression(&module), &create);
    }

    #[test]
    fn runtime_calls_keep_the_type_of_the_source_array() {
        let module = analyze(
            "build = proc() returns (array[bool])
                 return (array[bool]$[true])
             end build",
        );

        assert_eq!(
            returned_expression(&module).typ,
            TypeSpec::Array(Box::new(TypeSpec::Bool))
        );
    }

    #[test]
    fn element_size_follows_the_documented_table() {
        let sizes = [
            (TypeSpec::Null, 1),
            (TypeSpec::Bool, 1),
            (TypeSpec::Char, 1),
            (TypeSpec::Int, 8),
            (TypeSpec::Real, 8),
            (TypeSpec::String, 8),
            (int_array(), 8),
        ];
        for (typ, size) in sizes {
            assert_eq!(element_size(&typ), size, "element size of {typ}");
        }
    }

    #[test]
    fn each_runtime_function_is_declared_once() {
        let module = analyze(
            "build = proc() returns (array[array[int]])
                 first: array[int] := array[int]$[1, 2]
                 second: array[int] := array[int]$[3]
                 return (array[array[int]]$[first, second, array[int]$[]])
             end build",
        );

        assert_eq!(
            module.external_prototypes,
            vec![
                Prototype {
                    name: ARRAY_CREATE.to_owned(),
                    args: vec![TypeSpec::Int, TypeSpec::Int],
                    returns: vec![int_array()],
                },
                Prototype {
                    name: ARRAY_ADDH.to_owned(),
                    args: vec![int_array(), TypeSpec::Int],
                    returns: vec![int_array()],
                },
            ]
        );
    }

    #[test]
    fn empty_constructor_declares_only_create() {
        let module = analyze(
            "build = proc() returns (array[int])
                 return (array[int]$[])
             end build",
        );

        let names: Vec<_> = module
            .external_prototypes
            .iter()
            .map(|proto| proto.name.as_str())
            .collect();
        assert_eq!(names, [ARRAY_CREATE]);
    }

    #[test]
    fn runtime_symbols_cannot_be_spelled_by_a_clu_identifier() {
        for name in [ARRAY_CREATE, ARRAY_ADDH] {
            assert_ne!(
                name,
                name.to_ascii_lowercase(),
                "{name} needs an uppercase letter"
            );
        }
    }

    #[test]
    fn programs_without_constructors_declare_no_runtime_functions() {
        let module = analyze(
            "build = proc(foo: array[int]) returns (array[int])
                 return (foo)
             end build",
        );

        assert!(module.external_prototypes.is_empty());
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
