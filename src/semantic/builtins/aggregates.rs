use super::{
    BuiltinType, ComponentOp, HelperOp, Implementation, InlineOp, OpType, Operation, RuntimeFn,
    UnionOp, BOOL, OWNER, OWNERS,
};

/// Allocates heap storage for a record constructor (`field_count`, `pointer_free`). Hidden from
/// `lookup` because CLU's `record$create` is not user-accessible (CLU §10.6.3, Appendix II.9).
pub static RECORD_CONSTRUCTOR_NEW: Operation = Operation {
    owner: BuiltinType::Record,
    name: "constructor_new",
    args: &[OpType::Int, OpType::Bool],
    returns: &[OpType::Owner],
    signals: &[],
    implementation: Implementation::Runtime(RuntimeFn {
        symbol: "CLU_RT_record_constructor_new",
        elem_size: false,
    }),
};

/// Allocates heap storage for a struct constructor (`field_count`, `pointer_free`). Hidden from
/// `lookup` because CLU's `struct$create` is not user-accessible (CLU §10.6.4, Appendix II.10).
pub static STRUCT_CONSTRUCTOR_NEW: Operation = Operation {
    owner: BuiltinType::Struct,
    name: "constructor_new",
    args: &[OpType::Int, OpType::Bool],
    returns: &[OpType::Owner],
    signals: &[],
    implementation: Implementation::Runtime(RuntimeFn {
        symbol: "CLU_RT_struct_constructor_new",
        elem_size: false,
    }),
};

// Both union kinds use the same GC-managed slot storage as records.
pub static ONEOF_NEW: Operation = Operation {
    owner: BuiltinType::Oneof,
    ..RECORD_CONSTRUCTOR_NEW
};
pub static VARIANT_NEW: Operation = Operation {
    owner: BuiltinType::Variant,
    ..RECORD_CONSTRUCTOR_NEW
};

const COMPONENT: &[OpType] = &[OpType::Component];

/// Reads a single named component of a `record` (`record$get_<name>`, Appendix II.9).
pub static RECORD_GET: Operation = Operation {
    owner: BuiltinType::Record,
    name: "get_",
    args: &[OpType::Owner],
    returns: COMPONENT,
    signals: &[],
    implementation: Implementation::Inline(InlineOp::Component(ComponentOp::Get)),
};

/// Reads a single named component of a `struct` (`struct$get_<name>`, Appendix II.10).
pub static STRUCT_GET: Operation = Operation {
    owner: BuiltinType::Struct,
    name: "get_",
    args: &[OpType::Owner],
    returns: COMPONENT,
    signals: &[],
    implementation: Implementation::Inline(InlineOp::Component(ComponentOp::Get)),
};

/// Replaces a single named component of a `record` (`record$set_<name>`, Appendix II.9).
pub static RECORD_SET: Operation = Operation {
    owner: BuiltinType::Record,
    name: "set_",
    args: &[OpType::Owner, OpType::Component],
    returns: &[],
    signals: &[],
    implementation: Implementation::Inline(InlineOp::Component(ComponentOp::Set)),
};

/// Gives a new struct with one named component replaced (`struct$replace_<name>`, Appendix II.10).
pub static STRUCT_REPLACE: Operation = Operation {
    owner: BuiltinType::Struct,
    name: "replace_",
    args: &[OpType::Owner, OpType::Component],
    returns: OWNER,
    signals: &[],
    implementation: Implementation::Helper(HelperOp::Replace),
};

pub(super) const fn union_op(
    owner: BuiltinType,
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    op: UnionOp,
) -> Operation {
    Operation {
        owner,
        name,
        args,
        returns,
        signals: if matches!(op, UnionOp::Value) {
            &["wrong_tag"]
        } else {
            &[]
        },
        implementation: Implementation::Inline(InlineOp::Union(op)),
    }
}

pub(super) static UNION_OPS: &[Operation] = &[
    helper_op(
        BuiltinType::Oneof,
        "o2v",
        OWNER,
        &[OpType::OwnerVariant],
        HelperOp::ShallowCopy,
    ),
    helper_op(
        BuiltinType::Oneof,
        "v2o",
        &[OpType::OwnerVariant],
        OWNER,
        HelperOp::ShallowCopy,
    ),
    helper_op(
        BuiltinType::Oneof,
        "equal",
        OWNERS,
        BOOL,
        HelperOp::Compare("equal"),
    ),
    helper_op(
        BuiltinType::Oneof,
        "similar",
        OWNERS,
        BOOL,
        HelperOp::Compare("similar"),
    ),
    helper_op(BuiltinType::Oneof, "copy", OWNER, OWNER, HelperOp::Copy),
    Operation {
        owner: BuiltinType::Variant,
        name: "equal",
        args: OWNERS,
        returns: BOOL,
        signals: &[],
        implementation: Implementation::Inline(InlineOp::Identity),
    },
    helper_op(
        BuiltinType::Variant,
        "similar",
        OWNERS,
        BOOL,
        HelperOp::Compare("similar"),
    ),
    helper_op(
        BuiltinType::Variant,
        "similar1",
        OWNERS,
        BOOL,
        HelperOp::Compare("equal"),
    ),
    helper_op(BuiltinType::Variant, "copy", OWNER, OWNER, HelperOp::Copy),
    helper_op(
        BuiltinType::Variant,
        "copy1",
        OWNER,
        OWNER,
        HelperOp::ShallowCopy,
    ),
    union_op(
        BuiltinType::Variant,
        "v_gets_v",
        OWNERS, // target, source
        &[],
        UnionOp::Assign,
    ),
    union_op(
        BuiltinType::Variant,
        "v_gets_o",
        &[OpType::Owner, OpType::OwnerOneof], // target, source
        &[],
        UnionOp::Assign,
    ),
];

/// Operations whose CLU name is a fixed prefix followed by a field selector, such as `get_x` or
/// `set_x`.
pub(super) static SELECTOR_OPS: &[&Operation] = &[
    &RECORD_GET,
    &STRUCT_GET,
    &RECORD_SET,
    &STRUCT_REPLACE,
    &union_op(BuiltinType::Oneof, "make_", COMPONENT, OWNER, UnionOp::Make),
    &union_op(BuiltinType::Oneof, "is_", OWNER, BOOL, UnionOp::Is),
    &union_op(
        BuiltinType::Oneof,
        "value_",
        OWNER,
        COMPONENT,
        UnionOp::Value,
    ),
    &union_op(
        BuiltinType::Variant,
        "make_",
        COMPONENT,
        OWNER,
        UnionOp::Make,
    ),
    &union_op(BuiltinType::Variant, "is_", OWNER, BOOL, UnionOp::Is),
    &union_op(
        BuiltinType::Variant,
        "value_",
        OWNER,
        COMPONENT,
        UnionOp::Value,
    ),
    &union_op(
        BuiltinType::Variant,
        "change_",
        &[OpType::Owner, OpType::Component],
        &[],
        UnionOp::Change,
    ),
];

const fn helper_op(
    owner: BuiltinType,
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    op: HelperOp,
) -> Operation {
    Operation {
        owner,
        name,
        args,
        returns,
        signals: &[],
        implementation: Implementation::Helper(op),
    }
}

// The manual's record$equal is identity, but struct$equal compares components.
pub(super) static RECORD_OPS: &[Operation] = &[
    Operation {
        owner: BuiltinType::Record,
        name: "equal",
        args: OWNERS,
        returns: BOOL,
        signals: &[],
        implementation: Implementation::Inline(InlineOp::Identity),
    },
    helper_op(
        BuiltinType::Record,
        "similar",
        OWNERS,
        BOOL,
        HelperOp::Compare("similar"),
    ),
    helper_op(
        BuiltinType::Record,
        "similar1",
        OWNERS,
        BOOL,
        HelperOp::Compare("equal"),
    ),
    helper_op(
        BuiltinType::Record,
        "copy1",
        OWNER,
        OWNER,
        HelperOp::ShallowCopy,
    ),
    helper_op(BuiltinType::Record, "copy", OWNER, OWNER, HelperOp::Copy),
];

pub(super) static STRUCT_OPS: &[Operation] = &[
    helper_op(
        BuiltinType::Struct,
        "s2r",
        OWNER,
        &[OpType::OwnerRecord],
        HelperOp::ShallowCopy,
    ),
    helper_op(
        BuiltinType::Struct,
        "r2s",
        &[OpType::OwnerRecord],
        OWNER,
        HelperOp::ShallowCopy,
    ),
    helper_op(
        BuiltinType::Struct,
        "equal",
        OWNERS,
        BOOL,
        HelperOp::Compare("equal"),
    ),
    helper_op(
        BuiltinType::Struct,
        "similar",
        OWNERS,
        BOOL,
        HelperOp::Compare("similar"),
    ),
    helper_op(BuiltinType::Struct, "copy", OWNER, OWNER, HelperOp::Copy),
];
