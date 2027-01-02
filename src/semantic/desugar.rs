//! Simplify syntactic sugar in a semantic tree before code generation.
//!
//! Lowers:
//! - Array constructors: `array[T]$[low: a, b]` becomes
//!   `constructor_addh(constructor_fill(low, 1, a), b)`, held as one flat
//!   `Primary::ChainedCall` so that a long constructor doesn't build a deep tree.
//!   Empty arrays and arrays with the default low bound start with `array[T]$create`.
//! - Sequence constructors: `sequence[T]$[a, b]` becomes the same chain, starting from
//!   `sequence[T]$new()` and appending with the sequence constructor's own append.
//! - Prefix and infix operators (CLU §10.7): `a + b` becomes `T$add(a, b)`, `-a` becomes
//!   `T$minus(a)`, and negated comparisons such as `a ~< b` become `bool$not(T$lt(a, b))`.
//!   `cand` and `cor` stay as `Expression::BinaryExp` because they are short-circuit control flow.

use std::sync::Arc;

use super::builtins::{
    self, ARRAY_CREATE, CONSTRUCTOR_ADDH, CONSTRUCTOR_FILL, Operation, ResolvedOp,
    SEQUENCE_CONSTRUCTOR_ADDH, SEQUENCE_NEW,
};
use super::sem_tree::{
    Body, Cluster, Expression, FieldInit, Iter, IteratorTarget, Module, OthersHandler, OwnVar,
    Primary, Procedure, Routine, RoutineBody, Statement, TagArm, TopLevelItem, TypeSpec,
    TypedExpression, WhenHandler,
};
use crate::parser::ast;

const DEFAULT_LOW_BOUND: i64 = 1;

/// Desugar a semantic module, simplifying syntactic sugar.
pub fn desugar_module(module: Module) -> Module {
    let components = module
        .components
        .into_iter()
        .map(|item| match item {
            TopLevelItem::Procedure(proc) => TopLevelItem::Procedure(desugar_procedure(proc)),
            TopLevelItem::Iterator(iter) => TopLevelItem::Iterator(desugar_iter(iter)),
            TopLevelItem::Cluster(cluster) => TopLevelItem::Cluster(Cluster {
                own_vars: desugar_own_vars(cluster.own_vars),
                routines: cluster.routines.into_iter().map(desugar_routine).collect(),
                ..cluster
            }),
        })
        .collect();
    Module {
        components,
        external_prototypes: module.external_prototypes,
    }
}

fn desugar_routine(routine: Routine) -> Routine {
    match routine {
        Routine::Procedure(proc) => Routine::Procedure(desugar_procedure(proc)),
        Routine::Iterator(iter) => Routine::Iterator(desugar_iter(iter)),
    }
}

fn desugar_procedure(proc: Procedure) -> Procedure {
    Procedure {
        body: desugar_routine_body(proc.body),
        ..proc
    }
}

fn desugar_iter(iter: Iter) -> Iter {
    Iter {
        body: desugar_routine_body(iter.body),
        ..iter
    }
}

fn desugar_routine_body(body: RoutineBody) -> RoutineBody {
    RoutineBody {
        own_vars: desugar_own_vars(body.own_vars),
        statements: body.statements.into_iter().map(desugar_statement).collect(),
    }
}

fn desugar_own_vars(own_vars: Vec<OwnVar>) -> Vec<OwnVar> {
    own_vars
        .into_iter()
        .map(|own_var| OwnVar {
            init: own_var.init.map(desugar_statement),
            ..own_var
        })
        .collect()
}

fn desugar_statement(statement: Statement) -> Statement {
    match statement {
        Statement::Return(exprs) => Statement::Return(desugar_expressions(exprs)),
        Statement::Yield(exprs) => Statement::Yield(desugar_expressions(exprs)),
        Statement::Signal { name, values } => Statement::Signal {
            name,
            values: desugar_expressions(values),
        },
        Statement::Exit { name, values } => Statement::Exit {
            name,
            values: desugar_expressions(values),
        },
        Statement::Except {
            statement,
            handlers,
            others,
        } => Statement::Except {
            statement: Box::new(desugar_statement(*statement)),
            handlers: handlers
                .into_iter()
                .map(|handler| WhenHandler {
                    names: handler.names,
                    args: handler.args,
                    body: desugar_body(handler.body),
                })
                .collect(),
            others: others.map(|others| OthersHandler {
                var: others.var,
                body: desugar_body(others.body),
            }),
        },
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
        Statement::For {
            declares,
            vars,
            iterator,
            args,
            body,
        } => Statement::For {
            declares,
            vars,
            iterator: match iterator {
                IteratorTarget::Indirect(value) => {
                    IteratorTarget::Indirect(Box::new(desugar_expression(*value)))
                }
                other => other,
            },
            args: desugar_expressions(args),
            body: desugar_body(body),
        },
        Statement::While { condition, body } => Statement::While {
            condition: desugar_expression(condition),
            body: desugar_body(body),
        },
        Statement::TagCase {
            subject,
            arms,
            others,
        } => Statement::TagCase {
            subject: desugar_expression(subject),
            arms: arms
                .into_iter()
                .map(|arm| TagArm {
                    body: desugar_body(arm.body),
                    ..arm
                })
                .collect(),
            others: others.map(desugar_body),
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
    let typ = expr.typ;
    let exp = match expr.exp {
        Expression::Primary(primary) => Expression::Primary(desugar_primary(primary)),
        Expression::UnaryExp { op, exp } => desugar_unary(op, *exp, &typ),
        Expression::BinaryExp { op, left, right } => desugar_binary(op, *left, *right, &typ),
        Expression::Up(exp) => Expression::Up(Box::new(desugar_expression(*exp))),
        Expression::Down(exp) => Expression::Down(Box::new(desugar_expression(*exp))),
        Expression::ToAny(exp) => Expression::ToAny(Box::new(desugar_expression(*exp))),
    };
    TypedExpression { typ, exp }
}

/// Look up the built-in operation for a prefix operator, verifying the tree's operand and result
/// types match its signature. Returns `None` for malformed hand-built trees so we never rewrite
/// them into ill-typed calls.
fn unary_target(
    op: ast::UnaryOp,
    operand_typ: &TypeSpec,
    result_typ: &TypeSpec,
) -> Option<ResolvedOp> {
    let resolved = builtins::lookup(operand_typ, builtins::unary_operation(op))?;
    let [arg_typ] = resolved.args() else {
        return None;
    };
    let [ret_typ] = resolved.returns() else {
        return None;
    };
    (arg_typ == operand_typ && ret_typ == result_typ).then_some(resolved)
}

/// Rewrite `-a` / `~a` to `T$minus(a)` / `T$not(a)`.
fn desugar_unary(op: ast::UnaryOp, exp: TypedExpression, result_typ: &TypeSpec) -> Expression {
    let operand = desugar_expression(exp);
    match unary_target(op, &operand.typ, result_typ) {
        Some(resolved) => Expression::Primary(Primary::BuiltinCall {
            op: resolved,
            args: vec![operand],
        }),
        // Hand-built trees with an invalid operator stay untouched so codegen rejects them.
        None => Expression::UnaryExp {
            op,
            exp: Box::new(operand),
        },
    }
}

/// Look up the built-in operation for an infix operator, plus an outer `not` for negated
/// comparisons (`a ~< b` -> `bool$not(T$lt(a, b))`). Returns `None` for `cand`/`cor` (which stay
/// as short-circuit control flow) or when a hand-built tree's types don't match the signature.
fn binary_target(
    op: ast::BinaryOp,
    left_typ: &TypeSpec,
    right_typ: &TypeSpec,
    result_typ: &TypeSpec,
) -> Option<(ResolvedOp, Option<ResolvedOp>)> {
    let target = builtins::binary_operation(op)?;
    let resolved = builtins::lookup(left_typ, target.name)?;
    let [lhs_arg, rhs_arg] = resolved.args() else {
        return None;
    };
    if lhs_arg != left_typ || rhs_arg != right_typ {
        return None;
    }
    let [inner_typ] = resolved.returns() else {
        return None;
    };
    if !target.negated {
        return (inner_typ == result_typ).then_some((resolved, None));
    }
    let not_op = builtins::lookup(inner_typ, "not")?;
    let [not_arg] = not_op.args() else {
        return None;
    };
    let [not_ret] = not_op.returns() else {
        return None;
    };
    (not_arg == inner_typ && not_ret == result_typ).then_some((resolved, Some(not_op)))
}

/// Rewrite an infix operator to `T$op(left, right)` (or `bool$not(T$cmp(left, right))` when
/// negated), leaving `cand` and `cor` as `BinaryExp`.
fn desugar_binary(
    op: ast::BinaryOp,
    left: TypedExpression,
    right: TypedExpression,
    result_typ: &TypeSpec,
) -> Expression {
    let left = desugar_expression(left);
    let right = desugar_expression(right);
    let Some((resolved, not_op)) = binary_target(op, &left.typ, &right.typ, result_typ) else {
        // `cand`/`cor` stay as BinaryExp for short-circuit codegen; malformed hand-built nodes
        // stay untouched so codegen rejects them.
        return Expression::BinaryExp {
            op,
            left: Box::new(left),
            right: Box::new(right),
        };
    };
    let Some(not_op) = not_op else {
        return Expression::Primary(Primary::BuiltinCall {
            op: resolved,
            args: vec![left, right],
        });
    };
    // Negated comparisons (`~=`, `~<`, etc.) wrap the comparison call in `bool$not(...)`.
    let inner_typ = resolved.returns()[0].clone();
    let call = TypedExpression {
        typ: inner_typ,
        exp: Expression::Primary(Primary::BuiltinCall {
            op: resolved,
            args: vec![left, right],
        }),
    };
    Expression::Primary(Primary::BuiltinCall {
        op: not_op,
        args: vec![call],
    })
}

fn desugar_primary(primary: Primary) -> Primary {
    match primary {
        Primary::Indirect(target) => Primary::Indirect(Box::new(desugar_expression(*target))),
        Primary::Required(_)
        | Primary::Instance(_)
        | Primary::RoutineRef(_)
        | Primary::BuiltinRef(_)
        | Primary::Force(_) => primary,
        Primary::Invocation { target, args } => Primary::Invocation {
            target: Box::new(desugar_primary(*target)),
            args: desugar_expressions(args),
        },
        Primary::BuiltinCall { op, args } => desugar_builtin_call(op, args),
        Primary::ArrayConstructor {
            elem_type,
            low_bound,
            vals,
        } => desugar_array_constructor(elem_type, low_bound, vals),
        Primary::SequenceConstructor { elem_type, vals } => {
            desugar_sequence_constructor(elem_type, vals)
        }
        Primary::FieldConstructor { typ, fields } => Primary::FieldConstructor {
            typ,
            fields: fields
                .into_iter()
                .map(|field| FieldInit {
                    indices: field.indices,
                    value: desugar_expression(field.value),
                })
                .collect(),
        },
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
        | Primary::Parameter(_)
        | Primary::Identifier(_)
        | Primary::CheckedIdentifier(_) => primary,
    }
}

/// Desugar a `Primary::BuiltinCall`, peeling nested receiver-first built-in calls (such as deep
/// field-read and mixed `.a[1]` chains) iteratively so long chains cannot overflow the stack.
fn desugar_builtin_call(mut op: ResolvedOp, mut args: Vec<TypedExpression>) -> Primary {
    let mut chain = Vec::new();
    while !args.is_empty() {
        let mut rest = args.split_off(1);
        let first = args.pop().expect("args is non-empty");
        let first_typ = first.typ;
        match first.exp {
            Expression::Primary(Primary::BuiltinCall {
                op: inner_op,
                args: inner_args,
            }) => {
                let desugared_rest = desugar_expressions(rest);
                chain.push((op, first_typ, desugared_rest));
                op = inner_op;
                args = inner_args;
            }
            other => {
                args.push(TypedExpression {
                    typ: first_typ,
                    exp: other,
                });
                args.append(&mut rest);
                break;
            }
        }
    }
    let mut result = Primary::BuiltinCall {
        op,
        args: desugar_expressions(args),
    };
    while let Some((outer_op, first_typ, mut rest)) = chain.pop() {
        let mut rebuilt = Vec::with_capacity(1 + rest.len());
        rebuilt.push(TypedExpression {
            typ: first_typ,
            exp: Expression::Primary(result),
        });
        rebuilt.append(&mut rest);
        result = Primary::BuiltinCall {
            op: outer_op,
            args: rebuilt,
        };
    }
    result
}

fn desugar_array_constructor(
    elem_type: TypeSpec,
    low_bound: Option<Box<TypedExpression>>,
    vals: Vec<TypedExpression>,
) -> Primary {
    let array_type = TypeSpec::Array(Arc::new(elem_type));
    let explicit_low = low_bound.is_some();
    let low = match low_bound {
        Some(low) => desugar_expression(*low),
        None => int_literal(DEFAULT_LOW_BOUND),
    };
    let mut vals = vals.into_iter();
    // An empty array at INT_MIN would have an unrepresentable high bound, INT_MIN - 1.
    let start = if explicit_low && let Some(first) = vals.next() {
        Primary::BuiltinCall {
            op: owner_op(&CONSTRUCTOR_FILL, &array_type),
            args: vec![low, int_literal(1), desugar_expression(first)],
        }
    } else {
        Primary::BuiltinCall {
            op: owner_op(&ARRAY_CREATE, &array_type),
            args: vec![low],
        }
    };
    chain_appends(start, &CONSTRUCTOR_ADDH, array_type, vals)
}

fn desugar_sequence_constructor(elem_type: TypeSpec, vals: Vec<TypedExpression>) -> Primary {
    let sequence_type = TypeSpec::Sequence(Arc::new(elem_type));
    let new = Primary::BuiltinCall {
        op: owner_op(&SEQUENCE_NEW, &sequence_type),
        args: vec![],
    };
    chain_appends(
        new,
        &SEQUENCE_CONSTRUCTOR_ADDH,
        sequence_type,
        vals.into_iter(),
    )
}

/// Append each of `vals` to `start` with `append`, as one flat chain.
fn chain_appends(
    start: Primary,
    append: &'static Operation,
    owner: TypeSpec,
    vals: impl ExactSizeIterator<Item = TypedExpression>,
) -> Primary {
    if vals.len() == 0 {
        return start;
    }
    let rest = vals.map(desugar_expression).collect();
    Primary::ChainedCall {
        op: owner_op(append, &owner),
        first: Box::new(TypedExpression {
            typ: owner,
            exp: Expression::Primary(start),
        }),
        rest,
    }
}

fn owner_op(op: &'static Operation, owner: &TypeSpec) -> ResolvedOp {
    ResolvedOp::new(op, owner.clone()).expect("constructor operations apply to every element type")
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
        let proc = module.components[0]
            .procedures()
            .next()
            .expect("first component should define a procedure");
        match &proc.body.statements[0] {
            Statement::Return(exprs) => &exprs[0],
            statement => panic!("expected a return statement, got {statement:?}"),
        }
    }

    fn int_array() -> TypeSpec {
        TypeSpec::Array(Arc::new(TypeSpec::Int))
    }

    fn create(typ: &TypeSpec, low: i64) -> TypedExpression {
        TypedExpression {
            typ: typ.clone(),
            exp: Expression::Primary(Primary::BuiltinCall {
                op: owner_op(&ARRAY_CREATE, typ),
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
                op: owner_op(&CONSTRUCTOR_ADDH, &typ),
                first: Box::new(TypedExpression {
                    typ: typ.clone(),
                    exp: Expression::Primary(Primary::BuiltinCall {
                        op: owner_op(&CONSTRUCTOR_FILL, &typ),
                        args: vec![int_literal(5), int_literal(1), int_literal(10)],
                    }),
                }),
                rest: vec![int_literal(20)],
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

        let bool_array = TypeSpec::Array(Arc::new(TypeSpec::Bool));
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

    #[test]
    fn field_constructor_values_are_desugared() {
        let module = analyze(
            "bundle = record[n: int, xs: array[int]]
             build = proc() returns (bundle)
                 return (bundle${n: -(1 + 2), xs: array[int]$[3, 4]})
             end build",
        );

        let tree = format!("{module:#?}");
        assert!(
            !tree.contains("ArrayConstructor"),
            "array constructor left inside field constructor: {tree}"
        );
        assert!(
            !tree.contains("UnaryExp"),
            "unary operator left inside field constructor: {tree}"
        );
        assert!(
            !tree.contains("BinaryExp"),
            "binary operator left inside field constructor: {tree}"
        );
    }

    #[test]
    fn operators_desugar_to_the_same_tree_as_explicit_type_operations() {
        let check = |typ: &str, ret: &str, sugar: &str, explicit: &str| {
            let make_src = |expr: &str| {
                format!("f = proc(a: {typ}, b: {typ}) returns ({ret})\n    return ({expr})\nend f")
            };
            assert_eq!(
                analyze(&make_src(sugar)),
                analyze(&make_src(explicit)),
                "desugared `{sugar}` for `{typ}` should match `{explicit}`"
            );
        };

        let comparison_cases = [
            ("<", "lt", false),
            ("<=", "le", false),
            ("=", "equal", false),
            (">=", "ge", false),
            (">", "gt", false),
            ("~<", "lt", true),
            ("~<=", "le", true),
            ("~=", "equal", true),
            ("~>=", "ge", true),
            ("~>", "gt", true),
        ];

        for typ in ["int", "real", "char", "string"] {
            for (op, name, negated) in comparison_cases {
                let sugar = format!("a {op} b");
                let explicit = if negated {
                    format!("bool$not({typ}${name}(a, b))")
                } else {
                    format!("{typ}${name}(a, b)")
                };
                check(typ, "bool", &sugar, &explicit);
            }
        }

        for (sugar, explicit) in [
            ("a + b", "int$add(a, b)"),
            ("a - b", "int$sub(a, b)"),
            ("a * b", "int$mul(a, b)"),
            ("a / b", "int$div(a, b)"),
            ("a // b", "int$mod(a, b)"),
            ("a ** b", "int$power(a, b)"),
            ("-a", "int$minus(a)"),
        ] {
            check("int", "int", sugar, explicit);
        }

        for (sugar, explicit) in [
            ("a + b", "real$add(a, b)"),
            ("a - b", "real$sub(a, b)"),
            ("a * b", "real$mul(a, b)"),
            ("a / b", "real$div(a, b)"),
            ("a ** b", "real$power(a, b)"),
            ("-a", "real$minus(a)"),
        ] {
            check("real", "real", sugar, explicit);
        }

        for (sugar, explicit) in [
            ("a & b", "bool$and(a, b)"),
            ("a | b", "bool$or(a, b)"),
            ("~a", "bool$not(a)"),
            ("a = b", "bool$equal(a, b)"),
            ("a ~= b", "bool$not(bool$equal(a, b))"),
        ] {
            check("bool", "bool", sugar, explicit);
        }

        for (sugar, explicit) in [
            ("a = b", "null$equal(a, b)"),
            ("a ~= b", "bool$not(null$equal(a, b))"),
        ] {
            check("null", "bool", sugar, explicit);
        }

        check("string", "string", "a || b", "string$concat(a, b)");
    }

    #[test]
    fn cand_and_cor_stay_binary_expressions_with_desugared_operands() {
        let module = analyze(
            "f = proc(a: int, b: int, flag: bool) returns (bool)
                 return ((a + 1 < b) cand (a ~= 0 cor ~flag))
             end f",
        );

        let Expression::BinaryExp {
            op: ast::BinaryOp::Cand,
            left,
            right,
        } = &returned_expression(&module).exp
        else {
            panic!("expected outer cand BinaryExp");
        };

        assert!(matches!(
            &left.exp,
            Expression::Primary(Primary::BuiltinCall { .. })
        ));

        let Expression::BinaryExp {
            op: ast::BinaryOp::Cor,
            left: inner_left,
            right: inner_right,
        } = &right.exp
        else {
            panic!("expected inner cor BinaryExp");
        };

        assert!(matches!(
            &inner_left.exp,
            Expression::Primary(Primary::BuiltinCall { .. })
        ));
        assert!(matches!(
            &inner_right.exp,
            Expression::Primary(Primary::BuiltinCall { .. })
        ));

        let tree = format!("{module:#?}");
        assert!(
            !tree.contains("UnaryExp"),
            "unexpected UnaryExp left in tree: {tree}"
        );
        assert_eq!(
            tree.matches("BinaryExp").count(),
            2,
            "unexpected BinaryExp left in tree: {tree}"
        );
    }

    #[test]
    fn desugar_leaves_unresolvable_hand_built_operators_intact() {
        let module_with_expr = |expr: TypedExpression| Module {
            components: vec![TopLevelItem::Procedure(Procedure {
                parameters: Default::default(),
                name: "f".to_owned(),
                arg_list: vec![],
                returns: vec![expr.typ.clone()],
                signals: vec![],
                body: RoutineBody {
                    own_vars: vec![],
                    statements: vec![Statement::Return(vec![expr])],
                },
            })],
            external_prototypes: vec![],
        };

        let unary_module = module_with_expr(TypedExpression {
            typ: TypeSpec::Bool,
            exp: Expression::UnaryExp {
                op: ast::UnaryOp::Not,
                exp: Box::new(int_literal(5)),
            },
        });
        assert_eq!(desugar_module(unary_module.clone()), unary_module);

        let bool_literal = |value: bool| TypedExpression {
            typ: TypeSpec::Bool,
            exp: Expression::Primary(Primary::BoolLiteral(value)),
        };
        let binary_module = module_with_expr(TypedExpression {
            typ: TypeSpec::Bool,
            exp: Expression::BinaryExp {
                op: ast::BinaryOp::Add,
                left: Box::new(bool_literal(true)),
                right: Box::new(bool_literal(false)),
            },
        });
        assert_eq!(desugar_module(binary_module.clone()), binary_module);

        let mismatched_rhs = module_with_expr(TypedExpression {
            typ: TypeSpec::Int,
            exp: Expression::BinaryExp {
                op: ast::BinaryOp::Add,
                left: Box::new(int_literal(1)),
                right: Box::new(bool_literal(true)),
            },
        });
        assert_eq!(desugar_module(mismatched_rhs.clone()), mismatched_rhs);

        let wrong_result_type = module_with_expr(TypedExpression {
            typ: TypeSpec::Bool,
            exp: Expression::BinaryExp {
                op: ast::BinaryOp::Add,
                left: Box::new(int_literal(1)),
                right: Box::new(int_literal(2)),
            },
        });
        assert_eq!(desugar_module(wrong_result_type.clone()), wrong_result_type);
    }

    #[test]
    fn except_statement_and_handlers_are_desugared() {
        let module = analyze(
            "f = proc(a: array[int], x: int) returns (int)
                 x := a[1] + (-x)
                     except
                         when bounds:
                             return (1 + 2)
                         when overflow:
                             a[1] := array[int]$[3][1]
                     end
                 return (x)
             end f",
        );

        let tree = format!("{module:#?}");
        assert!(
            !tree.contains("UnaryExp"),
            "unexpected UnaryExp left in tree: {tree}"
        );
        assert!(
            !tree.contains("BinaryExp"),
            "unexpected BinaryExp left in tree: {tree}"
        );
        assert!(
            !tree.contains("ArrayConstructor"),
            "unexpected ArrayConstructor left in tree: {tree}"
        );
    }

    #[test]
    fn yield_expressions_are_desugared() {
        let module = analyze(
            "it = iter(a: array[int], x: int) yields (int)
                 yield (a[1] + (-x))
             end it",
        );

        let tree = format!("{module:#?}");
        assert!(
            !tree.contains("UnaryExp"),
            "unexpected UnaryExp left in tree: {tree}"
        );
        assert!(
            !tree.contains("BinaryExp"),
            "unexpected BinaryExp left in tree: {tree}"
        );
    }
}
