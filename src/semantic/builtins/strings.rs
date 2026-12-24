use super::{runtime_op, BuiltinType, OpType, Operation, BOOL, BOUNDS, CHAR, INT, STRING};

const fn string_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    runtime_op(BuiltinType::String, name, args, returns, signals, symbol)
}

const STRINGS: &[OpType] = &[OpType::String, OpType::String];

pub(super) static STRING_OPS: &[Operation] = &[
    string_op("size", STRING, INT, &[], "CLU_RT_string_size"),
    string_op("empty", STRING, BOOL, &[], "CLU_RT_string_empty"),
    string_op(
        "fetch",
        &[OpType::String, OpType::Int], // string, index
        CHAR,
        BOUNDS,
        "CLU_RT_string_fetch",
    ),
    string_op(
        "indexs",
        STRINGS, // pattern, string
        INT,     // first matching index, or 0
        &[],
        "CLU_RT_string_indexs",
    ),
    string_op(
        "indexc",
        &[OpType::Char, OpType::String], // character, string
        INT,                             // first matching index, or 0
        &[],
        "CLU_RT_string_indexc",
    ),
    string_op("lt", STRINGS, BOOL, &[], "CLU_RT_string_lt"),
    string_op("le", STRINGS, BOOL, &[], "CLU_RT_string_le"),
    string_op("ge", STRINGS, BOOL, &[], "CLU_RT_string_ge"),
    string_op("gt", STRINGS, BOOL, &[], "CLU_RT_string_gt"),
    string_op("equal", STRINGS, BOOL, &[], "CLU_RT_string_equal"),
    // Strings are immutable, so two strings are the same object exactly when they're equal.
    string_op("similar", STRINGS, BOOL, &[], "CLU_RT_string_equal"),
    string_op("copy", STRING, STRING, &[], "CLU_RT_string_copy"),
    string_op("c2s", CHAR, STRING, &[], "CLU_RT_string_c2s"),
    string_op("concat", STRINGS, STRING, &[], "CLU_RT_string_concat"),
    string_op(
        "append",
        &[OpType::String, OpType::Char],
        STRING,
        &[],
        "CLU_RT_string_append",
    ),
    string_op(
        "rest",
        &[OpType::String, OpType::Int], // string, start index
        STRING,
        BOUNDS,
        "CLU_RT_string_rest",
    ),
    string_op(
        "substr",
        &[OpType::String, OpType::Int, OpType::Int], // string, start index, count
        STRING,
        &["bounds", "negative_size"],
        "CLU_RT_string_substr",
    ),
];
