use super::{runtime_op, BuiltinType, OpType, Operation, BOOL, OWNER, OWNERS, STRING};

const fn file_name_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    runtime_op(BuiltinType::FileName, name, args, returns, signals, symbol)
}

pub(super) static FILE_NAME_OPS: &[Operation] = &[
    file_name_op(
        "create",
        &[OpType::String; 4],
        OWNER,
        &["bad_format"],
        "CLU_RT_file_name_create",
    ),
    file_name_op(
        "parse",
        STRING,
        OWNER,
        &["bad_format"],
        "CLU_RT_file_name_parse",
    ),
    file_name_op("unparse", OWNER, STRING, &[], "CLU_RT_file_name_unparse"),
    file_name_op("get_dir", OWNER, STRING, &[], "CLU_RT_file_name_get_dir"),
    file_name_op("get_name", OWNER, STRING, &[], "CLU_RT_file_name_get_name"),
    file_name_op(
        "get_suffix",
        OWNER,
        STRING,
        &[],
        "CLU_RT_file_name_get_suffix",
    ),
    file_name_op(
        "get_other",
        OWNER,
        STRING,
        &[],
        "CLU_RT_file_name_get_other",
    ),
    file_name_op(
        "make_output",
        &[OpType::Owner, OpType::String],
        OWNER,
        &["bad_format"],
        "CLU_RT_file_name_make_output",
    ),
    file_name_op(
        "make_temp",
        &[OpType::String; 3],
        OWNER,
        &["bad_format"],
        "CLU_RT_file_name_make_temp",
    ),
    file_name_op("equal", OWNERS, BOOL, &[], "CLU_RT_file_name_equal"),
    file_name_op("similar", OWNERS, BOOL, &[], "CLU_RT_file_name_equal"),
    file_name_op("copy", OWNER, OWNER, &[], "CLU_RT_file_name_copy"),
];
