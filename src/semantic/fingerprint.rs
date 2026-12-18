//! Link compatibility for generic definitions. Only parameter positions and
//! public types count, so a specification can rename all its formals.

use super::instance::{Actual, Node};
use super::sem_tree::{FormalId, Parameter, TypeSpec};
use std::collections::HashMap;

pub(crate) fn routine(name: &str, parameters: &[&Parameter], typ: &TypeSpec) -> u64 {
    let mut hash = Fingerprint::new();
    for param in parameters {
        hash.number(u64::from(param.id().owner == name));
        hash.number(match param {
            Parameter::Type(_) => 0,
            Parameter::Constant(_, t) => type_key(t, &[], &mut HashMap::new()),
        });
    }
    hash.number(type_key(typ, parameters, &mut HashMap::new()));
    hash.0
}

// FNV-1a over fixed-width numbers and length-prefixed byte strings.
struct Fingerprint(u64);

impl Fingerprint {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }
    fn byte(&mut self, b: u8) {
        self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100000001b3)
    }
    fn number(&mut self, n: u64) {
        for b in n.to_le_bytes() {
            self.byte(b)
        }
    }
    fn bytes(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        for &b in bytes {
            self.byte(b)
        }
    }
}

type Nodes = HashMap<Node, u64>;

pub(crate) fn type_key(typ: &TypeSpec, params: &[&Parameter], nodes: &mut Nodes) -> u64 {
    let key = typ.shared_node();
    if let Some(hash) = key.and_then(|k| nodes.get(&k)) {
        return *hash;
    }
    let position = |id: &FormalId| {
        params
            .iter()
            .position(|p| p.id().as_ref() == id)
            .unwrap_or(params.len()) as u64
    };
    let mut child = |t: &TypeSpec| type_key(t, params, nodes);
    let mut h = Fingerprint::new();
    match typ {
        TypeSpec::Parameter(id) => {
            h.byte(0);
            h.number(position(id))
        }
        TypeSpec::Int => h.byte(1),
        TypeSpec::Real => h.byte(2),
        TypeSpec::Bool => h.byte(3),
        TypeSpec::Char => h.byte(4),
        TypeSpec::String => h.byte(5),
        TypeSpec::Null => h.byte(6),
        TypeSpec::Stream => h.byte(7),
        TypeSpec::Array(t) | TypeSpec::Sequence(t) => {
            h.byte(if matches!(typ, TypeSpec::Array(_)) {
                8
            } else {
                9
            });
            h.number(child(t));
        }
        TypeSpec::Record(f) | TypeSpec::Struct(f) | TypeSpec::Oneof(f) | TypeSpec::Variant(f) => {
            h.byte(match typ {
                TypeSpec::Record(_) => 10,
                TypeSpec::Struct(_) => 11,
                TypeSpec::Oneof(_) => 12,
                _ => 13,
            });
            for field in f.iter() {
                h.bytes(field.name.as_bytes());
                h.number(child(&field.typ));
            }
        }
        TypeSpec::Procedure(r) | TypeSpec::Iterator(r) => {
            h.byte(if matches!(typ, TypeSpec::Procedure(_)) {
                14
            } else {
                15
            });
            for types in [&r.args, &r.results] {
                h.number(types.len() as u64);
                for t in types {
                    h.number(child(t))
                }
            }
            for signal in &r.signals {
                h.bytes(signal.name.as_bytes());
                h.number(signal.types.len() as u64);
                for t in &signal.types {
                    h.number(child(t))
                }
            }
        }
        TypeSpec::Cluster(c) => {
            h.byte(16);
            h.bytes(c.name.as_bytes());
            for arg in &c.actuals {
                match arg {
                    Actual::Type(t) => {
                        h.byte(0);
                        h.number(child(t))
                    }
                    Actual::Int(n) => {
                        h.byte(1);
                        h.number(*n as u64)
                    }
                    Actual::Real(n) => {
                        h.byte(2);
                        h.number(*n)
                    }
                    Actual::Bool(b) => {
                        h.byte(3);
                        h.byte((*b).into())
                    }
                    Actual::Char(c) => {
                        h.byte(4);
                        h.byte(c.0)
                    }
                    Actual::String(s) => {
                        h.byte(5);
                        h.bytes(&s.0)
                    }
                    Actual::Null => h.byte(6),
                    Actual::Parameter(id) => {
                        h.byte(7);
                        h.number(position(id))
                    }
                }
            }
        }
    }
    if let Some(key) = key {
        nodes.insert(key, h.0);
    }
    h.0
}
