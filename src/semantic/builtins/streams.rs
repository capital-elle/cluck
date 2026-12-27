use super::{
    identity_ops, runtime_op, BuiltinType, Implementation, OpType, Operation, RuntimeFn, BOOL,
    CHAR, INT, OWNER, STRING,
};

const NOT_POSSIBLE: &[&str] = &["not_possible"];
const INPUT_SIGNALS: &[&str] = &["end_of_file", "not_possible"];
const FIELD_SIGNALS: &[&str] = &["negative_field_width", "not_possible"];
const STREAM_AND_BOOL: &[OpType] = &[OpType::Owner, OpType::Bool]; // stream, buffered
const STREAM_AND_CHAR: &[OpType] = &[OpType::Owner, OpType::Char]; // stream, character
const STREAM_AND_STRING: &[OpType] = &[OpType::Owner, OpType::String];
const STREAM_AND_INT: &[OpType] = &[OpType::Owner, OpType::Int];
const STREAM_STRING_AND_INT: &[OpType] = &[
    OpType::Owner,  // stream
    OpType::String, // text
    OpType::Int,    // field width
];

pub(super) static STREAM_IDENTITY_OPS: &[Operation] = &identity_ops(BuiltinType::Stream);

const fn stream_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    runtime_op(BuiltinType::Stream, name, args, returns, signals, symbol)
}

pub(super) static STREAM_OPS: &[Operation] = &[
    stream_op(
        "get_date",
        OWNER,
        &[OpType::Date],
        NOT_POSSIBLE,
        "CLU_RT_stream_get_date",
    ),
    stream_op(
        "set_date",
        &[OpType::Owner, OpType::Date], // stream, modification date
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_set_date",
    ),
    stream_op(
        "open",
        &[OpType::FileName, OpType::String], // file name, mode
        OWNER,
        NOT_POSSIBLE,
        "CLU_RT_stream_open",
    ),
    stream_op(
        "get_name",
        OWNER,
        &[OpType::FileName],
        NOT_POSSIBLE,
        "CLU_RT_stream_get_name",
    ),
    stream_op(
        "create_input",
        STRING, // initial contents
        OWNER,
        &[],
        "CLU_RT_stream_create_input",
    ),
    stream_op(
        "create_output",
        &[],
        OWNER,
        &[],
        "CLU_RT_stream_create_output",
    ),
    stream_op(
        "get_contents",
        OWNER,
        STRING,
        NOT_POSSIBLE,
        "CLU_RT_stream_get_contents",
    ),
    stream_op(
        "primary_input",
        &[],
        OWNER,
        &[],
        "CLU_RT_stream_primary_input",
    ),
    stream_op(
        "primary_output",
        &[],
        OWNER,
        &[],
        "CLU_RT_stream_primary_output",
    ),
    stream_op(
        "error_output",
        &[],
        OWNER,
        &[],
        "CLU_RT_stream_error_output",
    ),
    stream_op("can_read", OWNER, BOOL, &[], "CLU_RT_stream_can_read"),
    stream_op("can_write", OWNER, BOOL, &[], "CLU_RT_stream_can_write"),
    stream_op("is_closed", OWNER, BOOL, &[], "CLU_RT_stream_is_closed"),
    stream_op("is_terminal", OWNER, BOOL, &[], "CLU_RT_stream_is_terminal"),
    stream_op("getc", OWNER, CHAR, INPUT_SIGNALS, "CLU_RT_stream_getc"),
    stream_op(
        "getc_image",
        OWNER,
        CHAR,
        INPUT_SIGNALS,
        "CLU_RT_stream_getc_image",
    ),
    stream_op("peekc", OWNER, CHAR, INPUT_SIGNALS, "CLU_RT_stream_peekc"),
    stream_op("empty", OWNER, BOOL, NOT_POSSIBLE, "CLU_RT_stream_empty"),
    stream_op("getl", OWNER, STRING, INPUT_SIGNALS, "CLU_RT_stream_getl"),
    stream_op(
        "gets",
        STREAM_AND_STRING, // stream, terminators
        STRING,            // text
        INPUT_SIGNALS,
        "CLU_RT_stream_gets",
    ),
    stream_op(
        "getbuf",
        STREAM_AND_STRING, // stream, terminators
        STRING,            // text
        INPUT_SIGNALS,
        "CLU_RT_stream_getbuf",
    ),
    stream_op("get_prompt", OWNER, STRING, &[], "CLU_RT_stream_get_prompt"),
    stream_op(
        "set_prompt",
        STREAM_AND_STRING, // stream, prompt
        &[],
        &[],
        "CLU_RT_stream_set_prompt",
    ),
    stream_op(
        "get_input_buffered",
        OWNER,
        BOOL,
        &[],
        "CLU_RT_stream_get_input_buffered",
    ),
    stream_op(
        "set_input_buffered",
        STREAM_AND_BOOL,
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_set_input_buffered",
    ),
    stream_op(
        "get_output_buffered",
        OWNER,
        BOOL,
        &[],
        "CLU_RT_stream_get_output_buffered",
    ),
    stream_op(
        "set_output_buffered",
        STREAM_AND_BOOL,
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_set_output_buffered",
    ),
    stream_op(
        "putc",
        STREAM_AND_CHAR,
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_putc",
    ),
    stream_op(
        "putc_image",
        STREAM_AND_CHAR,
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_putc_image",
    ),
    stream_op(
        "puts",
        STREAM_AND_STRING, // stream, text
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_puts",
    ),
    stream_op(
        "putl",
        STREAM_AND_STRING, // stream, text
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_putl",
    ),
    stream_op(
        "putzero",
        STREAM_STRING_AND_INT,
        &[],
        FIELD_SIGNALS,
        "CLU_RT_stream_putzero",
    ),
    stream_op(
        "putleft",
        STREAM_STRING_AND_INT,
        &[],
        FIELD_SIGNALS,
        "CLU_RT_stream_putleft",
    ),
    stream_op(
        "putright",
        STREAM_STRING_AND_INT,
        &[],
        FIELD_SIGNALS,
        "CLU_RT_stream_putright",
    ),
    stream_op(
        "putspace",
        STREAM_AND_INT, // stream, width
        &[],
        FIELD_SIGNALS,
        "CLU_RT_stream_putspace",
    ),
    stream_op(
        "get_lineno",
        OWNER,
        INT, // line number
        INPUT_SIGNALS,
        "CLU_RT_stream_get_lineno",
    ),
    stream_op(
        "set_lineno",
        STREAM_AND_INT, // stream, line number
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_set_lineno",
    ),
    stream_op(
        "get_line_length",
        OWNER,
        INT,
        &["no_limit"],
        "CLU_RT_stream_get_line_length",
    ),
    stream_op(
        "get_page_length",
        OWNER,
        INT,
        &["no_limit"],
        "CLU_RT_stream_get_page_length",
    ),
    stream_op("reset", OWNER, &[], NOT_POSSIBLE, "CLU_RT_stream_reset"),
    stream_op("flush", OWNER, &[], &[], "CLU_RT_stream_flush"),
    stream_op("close", OWNER, &[], &[], "CLU_RT_stream_close"),
];

pub(super) static ISTREAM_IDENTITY_OPS: &[Operation] = &identity_ops(BuiltinType::Istream);

const fn istream_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    runtime_op(BuiltinType::Istream, name, args, returns, signals, symbol)
}

pub(super) static ISTREAM_OPS: &[Operation] = &[
    istream_op(
        "open",
        &[OpType::FileName, OpType::String], // file name, mode
        OWNER,
        NOT_POSSIBLE,
        "CLU_RT_istream_open",
    ),
    istream_op(
        "get_name",
        OWNER,
        &[OpType::FileName],
        &[],
        "CLU_RT_istream_get_name",
    ),
    istream_op(
        "get_date",
        OWNER,
        &[OpType::Date],
        NOT_POSSIBLE,
        "CLU_RT_stream_get_date",
    ),
    istream_op(
        "set_date",
        &[OpType::Owner, OpType::Date], // stream, modification date
        &[],
        NOT_POSSIBLE,
        "CLU_RT_stream_set_date",
    ),
    istream_op("can_read", OWNER, BOOL, &[], "CLU_RT_stream_can_read"),
    istream_op("can_write", OWNER, BOOL, &[], "CLU_RT_stream_can_write"),
    istream_op("is_closed", OWNER, BOOL, &[], "CLU_RT_stream_is_closed"),
    istream_op("empty", OWNER, BOOL, &[], "CLU_RT_istream_empty"),
    istream_op("reset", OWNER, &[], NOT_POSSIBLE, "CLU_RT_istream_reset"),
    istream_op("flush", OWNER, &[], &[], "CLU_RT_stream_flush"),
    istream_op("close", OWNER, &[], &[], "CLU_RT_stream_close"),
];

const fn image_pair(
    owner: BuiltinType,
    encode: Implementation,
    decode: Implementation,
) -> [Operation; 2] {
    [
        Operation {
            owner,
            name: "encode",
            args: &[OpType::Owner, OpType::Istream], // value, image stream
            returns: &[],
            signals: NOT_POSSIBLE,
            implementation: encode,
        },
        Operation {
            owner,
            name: "decode",
            args: &[OpType::Istream],
            returns: OWNER,
            signals: INPUT_SIGNALS,
            implementation: decode,
        },
    ]
}

const fn image_ops(
    owner: BuiltinType,
    encode: &'static str,
    decode: &'static str,
) -> [Operation; 2] {
    image_pair(
        owner,
        Implementation::Runtime(RuntimeFn {
            symbol: encode,
            elem_size: false,
        }),
        Implementation::Runtime(RuntimeFn {
            symbol: decode,
            elem_size: false,
        }),
    )
}

const fn unsupported_image(owner: BuiltinType) -> [Operation; 2] {
    image_ops(
        owner,
        "CLU_RT_unsupported_encode",
        "CLU_RT_unsupported_decode",
    )
}

const fn compound_image(owner: BuiltinType) -> [Operation; 2] {
    image_pair(
        owner,
        Implementation::Collection {
            symbol: "CLU_RT_image_encode",
            required: "encode",
        },
        Implementation::Collection {
            symbol: "CLU_RT_image_decode",
            required: "decode",
        },
    )
}

pub(super) static IMAGE_OPS: &[[Operation; 2]] = &[
    image_ops(
        BuiltinType::Null,
        "CLU_RT_null_encode",
        "CLU_RT_null_decode",
    ),
    image_ops(
        BuiltinType::Bool,
        "CLU_RT_bool_encode",
        "CLU_RT_bool_decode",
    ),
    image_ops(
        BuiltinType::Char,
        "CLU_RT_char_encode",
        "CLU_RT_char_decode",
    ),
    image_ops(BuiltinType::Int, "CLU_RT_int_encode", "CLU_RT_int_decode"),
    image_ops(
        BuiltinType::Real,
        "CLU_RT_real_encode",
        "CLU_RT_real_decode",
    ),
    image_ops(
        BuiltinType::String,
        "CLU_RT_string_encode",
        "CLU_RT_string_decode",
    ),
    image_ops(
        BuiltinType::FileName,
        "CLU_RT_file_name_encode",
        "CLU_RT_file_name_decode",
    ),
    image_ops(
        BuiltinType::Date,
        "CLU_RT_date_encode",
        "CLU_RT_date_decode",
    ),
    compound_image(BuiltinType::Array),
    compound_image(BuiltinType::Sequence),
    compound_image(BuiltinType::Record),
    compound_image(BuiltinType::Struct),
    compound_image(BuiltinType::Oneof),
    compound_image(BuiltinType::Variant),
    unsupported_image(BuiltinType::Stream),
    unsupported_image(BuiltinType::Istream),
    unsupported_image(BuiltinType::Procedure),
    unsupported_image(BuiltinType::Iterator),
];
