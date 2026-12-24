use super::{runtime_op, BuiltinType, OpType, Operation, BOOL, INT, OWNER, OWNERS, STRING};

pub const CLOCKS: &[(&str, &str)] = &[("now", "CLU_RT_now"), ("now_utc", "CLU_RT_now_utc")];

const fn date_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    runtime_op(BuiltinType::Date, name, args, returns, signals, symbol)
}

const DATE_FIELDS: &[OpType] = &[
    OpType::Int, // day
    OpType::Int, // month
    OpType::Int, // year
    OpType::Int, // hour
    OpType::Int, // minute
    OpType::Int, // second
];

const DATE_FIELDS_WITH_TZ: &[OpType] = &[
    OpType::Int,    // day
    OpType::Int,    // month
    OpType::Int,    // year
    OpType::Int,    // hour
    OpType::Int,    // minute
    OpType::Int,    // second
    OpType::String, // time zone
];

const DATE_FIELDS_WITH_FOLD: &[OpType] = &[
    OpType::Int,    // day
    OpType::Int,    // month
    OpType::Int,    // year
    OpType::Int,    // hour
    OpType::Int,    // minute
    OpType::Int,    // second
    OpType::String, // time zone
    OpType::Int,    // fold
];

pub(super) static DATE_OPS: &[Operation] = &[
    date_op(
        "create",
        DATE_FIELDS,
        OWNER,
        &["bad_format"],
        "CLU_RT_date_create",
    ),
    date_op(
        "create_with_tz",
        DATE_FIELDS_WITH_TZ,
        OWNER,
        &["bad_format", "unknown_tz"],
        "CLU_RT_date_create_with_tz",
    ),
    date_op(
        "create_with_fold",
        DATE_FIELDS_WITH_FOLD,
        OWNER,
        &["bad_format", "unknown_tz"],
        "CLU_RT_date_create_with_fold",
    ),
    date_op(
        "convert_to_tz",
        &[OpType::Owner, OpType::String], // date, target time zone
        OWNER,
        &["overflow", "unknown_tz"],
        "CLU_RT_date_convert_to_tz",
    ),
    date_op("to_utc", OWNER, OWNER, &["overflow"], "CLU_RT_date_to_utc"),
    date_op("get_all", OWNER, DATE_FIELDS, &[], "CLU_RT_date_get_all"),
    date_op(
        "get_all_with_tz",
        OWNER,
        DATE_FIELDS_WITH_TZ,
        &[],
        "CLU_RT_date_get_all_with_tz",
    ),
    date_op(
        "get_all_with_fold",
        OWNER,
        DATE_FIELDS_WITH_FOLD,
        &[],
        "CLU_RT_date_get_all_with_fold",
    ),
    date_op("get_fold", OWNER, INT, &[], "CLU_RT_date_get_fold"),
    date_op("is_ambiguous", OWNER, BOOL, &[], "CLU_RT_date_is_ambiguous"),
    date_op("earlier", OWNER, OWNER, &[], "CLU_RT_date_earlier"),
    date_op("later", OWNER, OWNER, &[], "CLU_RT_date_later"),
    date_op("get_day", OWNER, INT, &[], "CLU_RT_date_get_day"),
    date_op("get_month", OWNER, INT, &[], "CLU_RT_date_get_month"),
    date_op("get_year", OWNER, INT, &[], "CLU_RT_date_get_year"),
    date_op("get_hour", OWNER, INT, &[], "CLU_RT_date_get_hour"),
    date_op("get_minute", OWNER, INT, &[], "CLU_RT_date_get_minute"),
    date_op("get_second", OWNER, INT, &[], "CLU_RT_date_get_second"),
    date_op(
        "get_utc_offset",
        OWNER,
        INT, // seconds east of UTC
        &[],
        "CLU_RT_date_get_utc_offset",
    ),
    date_op("get_tz", OWNER, STRING, &[], "CLU_RT_date_get_tz"),
    date_op("unparse", OWNER, STRING, &[], "CLU_RT_date_unparse"),
    date_op(
        "unparse_date",
        OWNER,
        STRING,
        &[],
        "CLU_RT_date_unparse_date",
    ),
    date_op(
        "unparse_time",
        OWNER,
        STRING,
        &[],
        "CLU_RT_date_unparse_time",
    ),
    date_op("equal", OWNERS, BOOL, &[], "CLU_RT_date_equal"),
    date_op("similar", OWNERS, BOOL, &[], "CLU_RT_date_equal"),
    date_op(
        "same_instant",
        OWNERS,
        BOOL,
        &[],
        "CLU_RT_date_same_instant",
    ),
    date_op("lt", OWNERS, BOOL, &[], "CLU_RT_date_lt"),
    date_op("le", OWNERS, BOOL, &[], "CLU_RT_date_le"),
    date_op("gt", OWNERS, BOOL, &[], "CLU_RT_date_gt"),
    date_op("ge", OWNERS, BOOL, &[], "CLU_RT_date_ge"),
    date_op("copy", OWNER, OWNER, &[], "CLU_RT_date_copy"),
];
