//! Simplify syntactic sugar in a semantic tree before code generation.
//!
//! Lowers array constructors: `array[T]$[low: a, b]` becomes
//! `constructor_addh(constructor_addh(array[T]$create(low), a), b)`, held as one flat
//! `Primary::ChainedCall` so that a long constructor doesn't build a deep tree.

use super::builtins::{Operation, ResolvedOp, ARRAY_CREATE, CONSTRUCTOR_ADDH};
use super::sem_tree::{
    Body, Expression, Module, OwnVar, Primary, Procedure, RoutineBody, Statement, TopLevelItem,
    TypeSpec, TypedExpression,
};

const DEFAULT_LOW_BOUND: i64 = 1;

/// Desugar a semantic module, simplifying syntactic sugar.
pub fn desugar_module(module: Module) -> Module {
    let components = module
        .components
        .into_iter()
        .map(|item| match item {
            TopLevelItem::Procedure(proc) => TopLevelItem::Procedure(desugar_procedure(proc)),
        })
        .collect();
    Module {
        components,
        external_prototypes: module.external_prototypes,
    }
}

fn desugar_procedure(proc: Procedure) -> Procedure {
    Procedure {
        body: desugar_routine_body(proc.body),
        ..proc
    }
}

fn desugar_routine_body(body: RoutineBody) -> RoutineBody {
    RoutineBody {
        own_vars: body
            .own_vars
            .into_iter()
            .map(|own_var| OwnVar {
                init: own_var.init.map(desugar_statement),
                ..own_var
            })
            .collect(),
        statements: body.statements.into_iter().map(desugar_statement).collect(),
    }
}

fn desugar_statement(statement: Statement) -> Statement {
    match statement {
        Statement::Return(exprs) => Statement::Return(desugar_expressions(exprs)),
        Statement::InitializeVariable { name, typ, exp } => Statement::InitializeVariable {
            name,
            typ,
            exp: desugar_expression(exp),
        },
        Statement::Assign { name, exp } => Statement::Assign {
            name,
            exp: desugar_expression(exp),
        },
        Statement::MultiAssign { names, exps } => Statement::MultiAssign {
            names,
            exps: desugar_expressions(exps),
        },
        Statement::MultiAssignInvocation {
            names,
            target,
            args,
        } => Statement::MultiAssignInvocation {
            names,
            target: desugar_primary(target),
            args: desugar_expressions(args),
        },
        Statement::MultiAssignBuiltinCall { names, op, args } => {
            Statement::MultiAssignBuiltinCall {
                names,
                op,
                args: desugar_expressions(args),
            }
        }
        Statement::DeclInit { vars, assign } => Statement::DeclInit {
            vars,
            assign: Box::new(desugar_statement(*assign)),
        },
        Statement::If {
            condition,
            then,
            else_,
        } => Statement::If {
            condition: desugar_expression(condition),
            then: desugar_body(then),
            else_: else_.map(desugar_body),
        },
        Statement::While { condition, body } => Statement::While {
            condition: desugar_expression(condition),
            body: desugar_body(body),
        },
        Statement::Block(body) => Statement::Block(desugar_body(body)),
        Statement::Invocation { target, args } => Statement::Invocation {
            target: desugar_primary(target),
            args: desugar_expressions(args),
        },
        Statement::BuiltinCall { op, args } => Statement::BuiltinCall {
            op,
            args: desugar_expressions(args),
        },
        Statement::Decl { .. } | Statement::Break | Statement::Continue => statement,
    }
}

fn desugar_body(body: Body) -> Body {
    Body {
        statements: body.statements.into_iter().map(desugar_statement).collect(),
    }
}

fn desugar_expressions(exprs: Vec<TypedExpression>) -> Vec<TypedExpression> {
    exprs.into_iter().map(desugar_expression).collect()
}

fn desugar_expression(expr: TypedExpression) -> TypedExpression {
    let exp = match expr.exp {
        Expression::Primary(primary) => Expression::Primary(desugar_primary(primary)),
        Expression::UnaryExp { op, exp } => Expression::UnaryExp {
            op,
            exp: Box::new(desugar_expression(*exp)),
        },
        Expression::BinaryExp { op, left, right } => Expression::BinaryExp {
            op,
            left: Box::new(desugar_expression(*left)),
            right: Box::new(desugar_expression(*right)),
        },
    };
    TypedExpression { exp, ..expr }
}

fn desugar_primary(primary: Primary) -> Primary {
    match primary {
        Primary::Invocation { target, args } => Primary::Invocation {
            target: Box::new(desugar_primary(*target)),
            args: desugar_expressions(args),
        },
        Primary::BuiltinCall { op, args } => Primary::BuiltinCall {
            op,
            args: desugar_expressions(args),
        },
        Primary::ArrayConstructor {
            elem_type,
            low_bound,
            vals,
        } => desugar_array_constructor(elem_type, low_bound, vals),
        Primary::ChainedCall { op, first, rest } => Primary::ChainedCall {
            op,
            first: Box::new(desugar_expression(*first)),
            rest: desugar_expressions(rest),
        },
        Primary::Nil
        | Primary::BoolLiteral(_)
        | Primary::IntLiteral(_)
        | Primary::RealLiteral(_)
        | Primary::CharLiteral(_)
        | Primary::StringLiteral(_)
        | Primary::Identifier(_) => primary,
    }
}

fn desugar_array_constructor(
    elem_type: TypeSpec,
    low_bound: Option<Box<TypedExpression>>,
    vals: Vec<TypedExpression>,
) -> Primary {
    let low = match low_bound {
        Some(low) => desugar_expression(*low),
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
    let rest = desugar_expressions(vals);
    Primary::ChainedCall {
        op: array_op(&CONSTRUCTOR_ADDH, &array_type),
        first: Box::new(TypedExpression {
            typ: array_type,
            exp: Expression::Primary(create),
        }),
        rest,
    }
}

fn array_op(op: &'static Operation, array_type: &TypeSpec) -> ResolvedOp {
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
             pair_arr = proc(a: array[int]) returns (array[int], array[int])
                 return (a, a)
             end pair_arr
             start_up = proc() returns (int)
                 v: array[int] := array[int]$[size(array[int]$[1]): 1]
                 w: array[int] := array[int]$[0]
                 v := array[int]$[size(array[int]$[7]) + size(array[int]$[8]): 1]
                 v, w := array[int]$[10], array[int]$[11]
                 v, w := pair_arr(array[int]$[12])
                 x, y: array[int] := pair_arr(array[int]$[13])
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
