use super::{
    BOOL, BOUNDS, BuiltinType, ELEM, INT, INTS, Implementation, InlineOp, OWNER, OWNERS, OpType,
    Operation, RuntimeFn, runtime_op,
};

pub static ARRAY_CREATE: Operation = array_op(
    "create",
    INT, // low bound
    &[],
    "CLU_RT_array_create",
);

const fn array_op(
    name: &'static str,
    args: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    Operation {
        owner: BuiltinType::Array,
        name,
        args,
        returns: &[OpType::Owner],
        signals,
        implementation: Implementation::Runtime(RuntimeFn {
            symbol,
            elem_size: true,
        }),
    }
}

const ARRAY_FILL: Operation = array_op(
    "fill",
    &[OpType::Int, OpType::Int, OpType::Elem], // low bound, size, element
    &["negative_size"],
    "CLU_RT_array_fill",
);

/// The constructor always fills one slot, so it cannot signal negative_size.
pub static CONSTRUCTOR_FILL: Operation = Operation {
    name: "constructor_fill",
    signals: &[],
    ..ARRAY_FILL
};

pub(super) static ARRAY_CREATION_OPS: &[Operation] = &[
    array_op("new", &[], &[], "CLU_RT_array_new"),
    array_op(
        "predict",
        INTS, // low bound, predicted growth (negative for addl)
        &[],
        "CLU_RT_array_predict",
    ),
    ARRAY_FILL,
    Operation {
        owner: BuiltinType::Array,
        name: "fill_copy",
        args: &[OpType::Int, OpType::Int, OpType::Elem], // low bound, size, element
        returns: OWNER,
        signals: &["negative_size"],
        implementation: Implementation::Collection {
            symbol: "CLU_RT_array_fill_copy",
            required: "copy",
        },
    },
];

const fn collection_compare(
    owner: BuiltinType,
    name: &'static str,
    required: &'static str,
) -> Operation {
    Operation {
        owner,
        name,
        args: OWNERS,
        returns: BOOL,
        signals: &[],
        implementation: Implementation::Collection {
            symbol: "CLU_RT_collection_compare",
            required,
        },
    }
}

const fn collection_copy(owner: BuiltinType) -> Operation {
    Operation {
        owner,
        name: "copy",
        args: OWNER,
        returns: OWNER,
        signals: &[],
        implementation: Implementation::Collection {
            symbol: "CLU_RT_collection_copy",
            required: "copy",
        },
    }
}

pub(super) static ARRAY_ACCESS_OPS: &[Operation] = &[
    Operation {
        owner: BuiltinType::Array,
        name: "equal",
        args: OWNERS,
        returns: BOOL,
        signals: &[],
        implementation: Implementation::Inline(InlineOp::Identity),
    },
    collection_compare(BuiltinType::Array, "similar", "similar"),
    collection_compare(BuiltinType::Array, "similar1", "equal"),
    collection_copy(BuiltinType::Array),
    runtime_op(
        BuiltinType::Array,
        "copy1",
        OWNER,
        OWNER,
        &[],
        "CLU_RT_array_copy1",
    ),
    runtime_op(
        BuiltinType::Array,
        "low",
        OWNER,
        INT,
        &[],
        "CLU_RT_array_low",
    ),
    runtime_op(
        BuiltinType::Array,
        "high",
        OWNER,
        INT,
        &[],
        "CLU_RT_array_high",
    ),
    runtime_op(
        BuiltinType::Array,
        "size",
        OWNER,
        INT,
        &[],
        "CLU_RT_array_size",
    ),
    runtime_op(
        BuiltinType::Array,
        "empty",
        OWNER,
        BOOL,
        &[],
        "CLU_RT_array_empty",
    ),
    runtime_op(
        BuiltinType::Array,
        "fetch",
        &[OpType::Owner, OpType::Int], // array, index
        ELEM,
        BOUNDS,
        "CLU_RT_array_fetch",
    ),
    runtime_op(
        BuiltinType::Array,
        "store",
        &[OpType::Owner, OpType::Int, OpType::Elem], // array, index, element
        &[],
        BOUNDS,
        "CLU_RT_array_store",
    ),
    runtime_op(
        BuiltinType::Array,
        "bottom",
        &[OpType::Owner],
        ELEM,
        BOUNDS,
        "CLU_RT_array_bottom",
    ),
    runtime_op(
        BuiltinType::Array,
        "top",
        &[OpType::Owner],
        ELEM,
        BOUNDS,
        "CLU_RT_array_top",
    ),
];

pub(super) static ARRAY_RESIZE_OPS: &[Operation] = &[
    runtime_op(
        BuiltinType::Array,
        "addh",
        OWNER_AND_ELEM,
        &[],
        &[],
        "CLU_RT_array_addh",
    ),
    runtime_op(
        BuiltinType::Array,
        "addl",
        OWNER_AND_ELEM,
        &[],
        &[],
        "CLU_RT_array_addl",
    ),
    runtime_op(
        BuiltinType::Array,
        "remh",
        &[OpType::Owner],
        ELEM,
        BOUNDS,
        "CLU_RT_array_remh",
    ),
    runtime_op(
        BuiltinType::Array,
        "reml",
        &[OpType::Owner],
        ELEM,
        BOUNDS,
        "CLU_RT_array_reml",
    ),
    runtime_op(
        BuiltinType::Array,
        "set_low",
        &[OpType::Owner, OpType::Int], // array, new low bound
        &[],
        &[],
        "CLU_RT_array_set_low",
    ),
    runtime_op(
        BuiltinType::Array,
        "trim",
        &[OpType::Owner, OpType::Int, OpType::Int], // array, new low bound, maximum size
        &[],
        &["bounds", "negative_size"],
        "CLU_RT_array_trim",
    ),
];

const OWNER_AND_ELEM: &[OpType] = &[OpType::Owner, OpType::Elem];

/// Appends an element to an array and returns the array, so that an array constructor stays one
/// expression. This isn't `array$addh`, which returns nothing, so `lookup` can't find it, and it
/// has its own runtime symbol, so a module can declare both.
pub static CONSTRUCTOR_ADDH: Operation = Operation {
    owner: BuiltinType::Array,
    name: "constructor_addh",
    args: &[OpType::Owner, OpType::Elem],
    returns: &[OpType::Owner],
    signals: &[],
    implementation: Implementation::Runtime(RuntimeFn {
        symbol: "CLU_RT_array_constructor_addh",
        elem_size: false,
    }),
};

/// The empty sequence, which a sequence constructor also appends to (CLU §10.6.2).
pub static SEQUENCE_NEW: Operation = sized_sequence_op("new", &[], &[], "CLU_RT_sequence_new");

const fn sequence_op(
    name: &'static str,
    args: &'static [OpType],
    returns: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    runtime_op(BuiltinType::Sequence, name, args, returns, signals, symbol)
}

/// The sequence operations that are given the size of `t`, because they have no sequence to read
/// it from.
const fn sized_sequence_op(
    name: &'static str,
    args: &'static [OpType],
    signals: &'static [&'static str],
    symbol: &'static str,
) -> Operation {
    Operation {
        implementation: Implementation::Runtime(RuntimeFn {
            symbol,
            elem_size: true,
        }),
        ..sequence_op(name, args, OWNER, signals, symbol)
    }
}

pub(super) static SEQUENCE_OPS: &[Operation] = &[
    collection_compare(BuiltinType::Sequence, "equal", "equal"),
    collection_compare(BuiltinType::Sequence, "similar", "similar"),
    collection_copy(BuiltinType::Sequence),
    Operation {
        owner: BuiltinType::Sequence,
        name: "fill_copy",
        args: &[OpType::Int, OpType::Elem], // size, element
        returns: OWNER,
        signals: &["negative_size"],
        implementation: Implementation::Collection {
            symbol: "CLU_RT_sequence_fill_copy",
            required: "copy",
        },
    },
    sized_sequence_op(
        "fill",
        &[OpType::Int, OpType::Elem], // size, element
        &["negative_size"],
        "CLU_RT_sequence_fill",
    ),
    sized_sequence_op("e2s", ELEM, &[], "CLU_RT_sequence_e2s"),
    sequence_op("size", OWNER, INT, &[], "CLU_RT_sequence_size"),
    sequence_op("empty", OWNER, BOOL, &[], "CLU_RT_sequence_empty"),
    sequence_op(
        "fetch",
        &[OpType::Owner, OpType::Int], // sequence, index
        ELEM,
        BOUNDS,
        "CLU_RT_sequence_fetch",
    ),
    sequence_op("bottom", OWNER, ELEM, BOUNDS, "CLU_RT_sequence_bottom"),
    sequence_op("top", OWNER, ELEM, BOUNDS, "CLU_RT_sequence_top"),
    sequence_op(
        "replace",
        &[OpType::Owner, OpType::Int, OpType::Elem], // sequence, index, element
        OWNER,
        BOUNDS,
        "CLU_RT_sequence_replace",
    ),
    sequence_op("addh", OWNER_AND_ELEM, OWNER, &[], "CLU_RT_sequence_addh"),
    sequence_op("addl", OWNER_AND_ELEM, OWNER, &[], "CLU_RT_sequence_addl"),
    sequence_op("remh", OWNER, OWNER, BOUNDS, "CLU_RT_sequence_remh"),
    sequence_op("reml", OWNER, OWNER, BOUNDS, "CLU_RT_sequence_reml"),
    sequence_op("concat", OWNERS, OWNER, &[], "CLU_RT_sequence_concat"),
    sequence_op(
        "subseq",
        &[OpType::Owner, OpType::Int, OpType::Int], // sequence, start index, count
        OWNER,
        &["bounds", "negative_size"],
        "CLU_RT_sequence_subseq",
    ),
    sequence_op(
        "a2s",
        &[OpType::ElemArray],
        OWNER,
        &[],
        "CLU_RT_sequence_a2s",
    ),
    sequence_op(
        "s2a",
        OWNER,
        &[OpType::ElemArray],
        &[],
        "CLU_RT_sequence_s2a",
    ),
];

/// Appends an element to a sequence that a constructor is building, and returns it. Sequences are
/// immutable, so this is only safe before anything else can see the sequence, and `lookup` can't
/// find it.
pub static SEQUENCE_CONSTRUCTOR_ADDH: Operation = Operation {
    owner: BuiltinType::Sequence,
    name: "constructor_addh",
    args: &[OpType::Owner, OpType::Elem],
    returns: &[OpType::Owner],
    signals: &[],
    implementation: Implementation::Runtime(RuntimeFn {
        symbol: "CLU_RT_sequence_constructor_addh",
        elem_size: false,
    }),
};
