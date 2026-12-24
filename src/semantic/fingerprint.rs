//! Link compatibility for generic definitions. Only parameter positions and
//! public types count, so a specification can rename all its formals.

use super::instance::{Actual, Node};
use super::requirements::Requirement;
use super::sem_tree::{FormalId, Parameter, TypeSpec};
use std::collections::HashMap;

pub(crate) fn routine(
    name: &str,
    parameters: &[&Parameter],
    typ: &TypeSpec,
    required: &[Requirement],
) -> u64 {
    let mut hash = Fingerprint::new();
    for param in parameters {
        hash.number(u64::from(param.id().owner == name));
        hash.number(match param {
            Parameter::Type(_) => 0,
            Parameter::Constant(_, t) => type_key(t, &[], &mut HashMap::new()),
        });
    }
    hash.number(type_key(typ, parameters, &mut HashMap::new()));
    for req in required {
        hash.number(position(&req.formal, parameters));
        hash.bytes(req.name.as_bytes());
        hash.number(req.actuals.len() as u64);
        for a in &req.actuals {
            hash.actual(a, parameters, &mut HashMap::new());
        }
        hash.number(type_key(&req.typ, parameters, &mut HashMap::new()));
    }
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
    let mut child = |t: &TypeSpec| type_key(t, params, nodes);
    let mut h = Fingerprint::new();
    match typ {
        TypeSpec::Parameter(id) => {
            h.byte(0);
            h.number(position(id, params))
        }
        TypeSpec::Int => h.byte(1),
        TypeSpec::Real => h.byte(2),
        TypeSpec::Bool => h.byte(3),
        TypeSpec::Char => h.byte(4),
        TypeSpec::String => h.byte(5),
        TypeSpec::Null => h.byte(6),
        TypeSpec::Stream => h.byte(7),
        TypeSpec::Istream => h.byte(20),
        TypeSpec::Any => h.byte(17),
        TypeSpec::Date => h.byte(19),
        TypeSpec::FileName => h.byte(18),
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
                h.actual(arg, params, nodes);
            }
        }
    }
    if let Some(key) = key {
        nodes.insert(key, h.0);
    }
    h.0
}

fn position(id: &FormalId, params: &[&Parameter]) -> u64 {
    params
        .iter()
        .position(|p| p.id().as_ref() == id)
        .unwrap_or(params.len()) as u64
}

pub(super) fn actual_key(arg: &Actual, params: &[&Parameter]) -> u64 {
    let mut h = Fingerprint::new();
    h.actual(arg, params, &mut HashMap::new());
    h.0
}

impl Fingerprint {
    fn actual(&mut self, arg: &Actual, params: &[&Parameter], nodes: &mut Nodes) {
        match arg {
            Actual::Type(t) => {
                self.byte(0);
                self.number(type_key(t, params, nodes))
            }
            Actual::Int(n) => {
                self.byte(1);
                self.number(*n as u64)
            }
            Actual::Real(n) => {
                self.byte(2);
                self.number(*n)
            }
            Actual::Bool(b) => {
                self.byte(3);
                self.byte((*b).into())
            }
            Actual::Char(c) => {
                self.byte(4);
                self.byte(c.0)
            }
            Actual::String(s) => {
                self.byte(5);
                self.bytes(&s.0)
            }
            Actual::Null => self.byte(6),
            Actual::Parameter(id) => {
                self.byte(7);
                self.number(position(id, params))
            }
        }
    }
}
