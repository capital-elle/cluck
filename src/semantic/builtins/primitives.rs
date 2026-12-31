use super::{
    BOOL, BoolOp, BuiltinType, CHAR, CharOp, INT, INTS, Implementation, InlineOp, IntOp, NullOp,
    OpType, Operation, RealOp, runtime_op,
};

const NULL: &[OpType] = &[OpType::Null];
const NULLS: &[OpType] = &[OpType::Null, OpType::Null];
const BOOLS: &[OpType] = &[OpType::Bool, OpType::Bool];
const CHARS: &[OpType] = &[OpType::Char, OpType::Char];

const fn int_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    op: IntOp,
) -> Operation {
    Operation {
        owner: BuiltinType::Int,
        name,
        args,
        returns,
        signals,
        implementation: Implementation::Inline(InlineOp::Int(op)),
    }
}

pub(super) static INT_OPS: &[Operation] = &[
    int_op("add", INTS, INT, &["overflow"], IntOp::Add),
    int_op("sub", INTS, INT, &["overflow"], IntOp::Sub),
    int_op("mul", INTS, INT, &["overflow"], IntOp::Mul),
    int_op("minus", INT, INT, &["overflow"], IntOp::Minus),
    // Not in the manual. This follows PCLU.
    int_op("abs", INT, INT, &["overflow"], IntOp::Abs),
    int_op(
        "div",
        INTS, // dividend, divisor
        INT,
        &["zero_divide", "overflow"],
        IntOp::Div,
    ),
    int_op(
        "mod",
        INTS, // dividend, divisor
        INT,
        &["zero_divide", "overflow"],
        IntOp::Mod,
    ),
    int_op(
        "power",
        INTS, // base, exponent
        INT,
        &["negative_exponent", "overflow"],
        IntOp::Power,
    ),
    int_op("lt", INTS, BOOL, &[], IntOp::Lt),
    int_op("le", INTS, BOOL, &[], IntOp::Le),
    int_op("ge", INTS, BOOL, &[], IntOp::Ge),
    int_op("gt", INTS, BOOL, &[], IntOp::Gt),
    int_op("equal", INTS, BOOL, &[], IntOp::Equal),
    // Ints are immutable, so two ints are the same object exactly when they're equal.
    int_op("similar", INTS, BOOL, &[], IntOp::Equal),
    int_op("copy", INT, INT, &[], IntOp::Copy),
];

const fn real_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    op: RealOp,
) -> Operation {
    Operation {
        owner: BuiltinType::Real,
        name,
        args,
        returns,
        signals,
        implementation: Implementation::Inline(InlineOp::Real(op)),
    }
}

const REAL: &[OpType] = &[OpType::Real];
const REALS: &[OpType] = &[OpType::Real, OpType::Real];
const RANGE: &[&str] = &["overflow", "underflow"];

// There is no `mod`. Section 7.4 mentions `mod (//)` for reals, but Appendix II.4 and PCLU don't
// define it, so nothing says how it would treat signs or rounding.
pub(super) static REAL_OPS: &[Operation] = &[
    real_op("add", REALS, REAL, RANGE, RealOp::Add),
    real_op("sub", REALS, REAL, RANGE, RealOp::Sub),
    real_op("mul", REALS, REAL, RANGE, RealOp::Mul),
    real_op("minus", REAL, REAL, &[], RealOp::Minus),
    // Not in the manual. This follows PCLU, except that PCLU returns -0.0 unchanged.
    real_op("abs", REAL, REAL, &[], RealOp::Abs),
    real_op(
        "div",
        REALS, // dividend, divisor
        REAL,
        &["zero_divide", "overflow", "underflow"],
        RealOp::Div,
    ),
    real_op(
        "power",
        REALS, // base, exponent
        REAL,
        &["zero_divide", "complex_result", "overflow", "underflow"],
        RealOp::Power,
    ),
    real_op("i2r", INT, REAL, &["overflow"], RealOp::I2r),
    real_op("r2i", REAL, INT, &["overflow"], RealOp::R2i),
    real_op("trunc", REAL, INT, &["overflow"], RealOp::Trunc),
    runtime_op(
        BuiltinType::Real,
        "exponent",
        REAL,
        INT,
        &["undefined"],
        "CLU_RT_real_exponent",
    ),
    runtime_op(
        BuiltinType::Real,
        "mantissa",
        REAL,
        REAL,
        &[],
        "CLU_RT_real_mantissa",
    ),
    real_op("lt", REALS, BOOL, &[], RealOp::Lt),
    real_op("le", REALS, BOOL, &[], RealOp::Le),
    real_op("ge", REALS, BOOL, &[], RealOp::Ge),
    real_op("gt", REALS, BOOL, &[], RealOp::Gt),
    real_op("equal", REALS, BOOL, &[], RealOp::Equal),
    // Reals are immutable, so two reals are the same object exactly when they're equal.
    real_op("similar", REALS, BOOL, &[], RealOp::Equal),
    real_op("copy", REAL, REAL, &[], RealOp::Copy),
];

const fn null_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    op: NullOp,
) -> Operation {
    Operation {
        owner: BuiltinType::Null,
        name,
        args,
        returns,
        signals: &[],
        implementation: Implementation::Inline(InlineOp::Null(op)),
    }
}

pub(super) static NULL_OPS: &[Operation] = &[
    null_op("equal", NULLS, BOOL, NullOp::Equal),
    // Null is immutable, so two nulls are the same object exactly when they're equal.
    null_op("similar", NULLS, BOOL, NullOp::Equal),
    null_op("copy", NULL, NULL, NullOp::Copy),
];

const fn bool_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    op: BoolOp,
) -> Operation {
    Operation {
        owner: BuiltinType::Bool,
        name,
        args,
        returns,
        signals: &[],
        implementation: Implementation::Inline(InlineOp::Bool(op)),
    }
}

pub(super) static BOOL_OPS: &[Operation] = &[
    bool_op("and", BOOLS, BOOL, BoolOp::And),
    bool_op("or", BOOLS, BOOL, BoolOp::Or),
    bool_op("not", BOOL, BOOL, BoolOp::Not),
    bool_op("equal", BOOLS, BOOL, BoolOp::Equal),
    // Bools are immutable, so two bools are the same object exactly when they're equal.
    bool_op("similar", BOOLS, BOOL, BoolOp::Equal),
    bool_op("copy", BOOL, BOOL, BoolOp::Copy),
];

const fn char_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    op: CharOp,
) -> Operation {
    Operation {
        owner: BuiltinType::Char,
        name,
        args,
        returns,
        signals,
        implementation: Implementation::Inline(InlineOp::Char(op)),
    }
}

pub(super) static CHAR_OPS: &[Operation] = &[
    char_op("i2c", INT, CHAR, &["illegal_char"], CharOp::I2c),
    char_op("c2i", CHAR, INT, &[], CharOp::C2i),
    char_op("lt", CHARS, BOOL, &[], CharOp::Lt),
    char_op("le", CHARS, BOOL, &[], CharOp::Le),
    char_op("ge", CHARS, BOOL, &[], CharOp::Ge),
    char_op("gt", CHARS, BOOL, &[], CharOp::Gt),
    char_op("equal", CHARS, BOOL, &[], CharOp::Equal),
    // Chars are immutable, so two chars are the same object exactly when they're equal.
    char_op("similar", CHARS, BOOL, &[], CharOp::Equal),
    char_op("copy", CHAR, CHAR, &[], CharOp::Copy),
];

pub(super) static CONVERSION_OPS: &[Operation] = &[
    runtime_op(
        BuiltinType::Int,
        "parse",
        &[OpType::String],
        INT,
        &["bad_format", "overflow"],
        "CLU_RT_int_parse",
    ),
    runtime_op(
        BuiltinType::Int,
        "unparse",
        INT,
        &[OpType::String],
        &[],
        "CLU_RT_int_unparse",
    ),
    runtime_op(
        BuiltinType::Real,
        "parse",
        &[OpType::String],
        &[OpType::Real],
        &["bad_format", "overflow", "underflow"],
        "CLU_RT_real_parse",
    ),
    runtime_op(
        BuiltinType::Real,
        "unparse",
        &[OpType::Real],
        &[OpType::String],
        &[],
        "CLU_RT_real_unparse",
    ),
    runtime_op(
        BuiltinType::String,
        "s2ac",
        &[OpType::String],
        &[OpType::CharArray],
        &[],
        "CLU_RT_string_s2ac",
    ),
    runtime_op(
        BuiltinType::String,
        "ac2s",
        &[OpType::CharArray],
        &[OpType::String],
        &[],
        "CLU_RT_string_ac2s",
    ),
    runtime_op(
        BuiltinType::String,
        "s2sc",
        &[OpType::String],
        &[OpType::CharSequence],
        &[],
        "CLU_RT_string_s2sc",
    ),
    runtime_op(
        BuiltinType::String,
        "sc2s",
        &[OpType::CharSequence],
        &[OpType::String],
        &[],
        "CLU_RT_string_sc2s",
    ),
];
