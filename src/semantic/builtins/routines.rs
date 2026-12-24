use super::{
    identity_ops, BuiltinType, Implementation, OpType, Operation, CHAR, ELEM, INT, INTS, OWNER,
    STRING,
};

pub(super) static PROCEDURE_OPS: &[Operation] = &identity_ops(BuiltinType::Procedure);
pub(super) static ITERATOR_TYPE_OPS: &[Operation] = &identity_ops(BuiltinType::Iterator);

const fn iterator(
    owner: BuiltinType,
    name: &'static str,
    args: &'static [OpType],
    yields: &'static [OpType],
    symbol: &'static str,
) -> Operation {
    Operation {
        owner,
        name,
        args,
        returns: yields,
        signals: &[],
        implementation: Implementation::Iterator(symbol),
    }
}

pub(super) static ITERATORS: &[Operation] = &[
    iterator(
        BuiltinType::Int,
        "from_to",
        INTS, // first, last
        INT,
        "CLU_RT_int_from_to",
    ),
    iterator(
        BuiltinType::Int,
        "from_to_by",
        &[
            OpType::Int, // first
            OpType::Int, // last
            OpType::Int, // step
        ],
        INT,
        "CLU_RT_int_from_to_by",
    ),
    iterator(
        BuiltinType::String,
        "chars",
        STRING,
        CHAR,
        "CLU_RT_string_chars",
    ),
    iterator(
        BuiltinType::Array,
        "elements",
        OWNER,
        ELEM,
        "CLU_RT_array_elements",
    ),
    iterator(
        BuiltinType::Array,
        "indexes",
        OWNER,
        INT,
        "CLU_RT_array_indexes",
    ),
    iterator(
        BuiltinType::Sequence,
        "elements",
        OWNER,
        ELEM,
        "CLU_RT_sequence_elements",
    ),
    iterator(
        BuiltinType::Sequence,
        "indexes",
        OWNER,
        INT,
        "CLU_RT_sequence_indexes",
    ),
];
