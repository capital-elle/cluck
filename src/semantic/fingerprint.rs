//! Link compatibility for compiled routines. Only parameter positions and
//! public types count, so a specification can rename all its formals.

use super::instance::{Actual, Node};
use super::requirements::Requirement;
use super::sem_tree::{Fields, FormalId, Parameter, RoutineType, TypeSpec};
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
        TypeSpec::Array(t) => {
            h.byte(8);
            h.number(child(t));
        }
        TypeSpec::Sequence(t) => {
            h.byte(9);
            h.number(child(t));
        }
        TypeSpec::Record(f) => {
            h.byte(10);
            h.fields(f, &mut child);
        }
        TypeSpec::Struct(f) => {
            h.byte(11);
            h.fields(f, &mut child);
        }
        TypeSpec::Oneof(f) => {
            h.byte(12);
            h.fields(f, &mut child);
        }
        TypeSpec::Variant(f) => {
            h.byte(13);
            h.fields(f, &mut child);
        }
        TypeSpec::Procedure(r) => {
            h.byte(14);
            h.routine_type(r, &mut child);
        }
        TypeSpec::Iterator(r) => {
            h.byte(15);
            h.routine_type(r, &mut child);
        }
        TypeSpec::Cluster(c) => {
            h.byte(16);
            h.bytes(c.name.as_bytes());
            for arg in &c.actuals {
                h.actual(arg, params, nodes);
            }
        }
        TypeSpec::Any => h.byte(17),
        TypeSpec::FileName => h.byte(18),
        TypeSpec::Date => h.byte(19),
        TypeSpec::Istream => h.byte(20),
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
    fn fields(&mut self, fields: &Fields, child: &mut impl FnMut(&TypeSpec) -> u64) {
        for field in fields.iter() {
            self.bytes(field.name.as_bytes());
            self.number(child(&field.typ));
        }
    }

    fn routine_type(&mut self, r: &RoutineType, child: &mut impl FnMut(&TypeSpec) -> u64) {
        self.types(&r.args, child);
        self.types(&r.results, child);
        for signal in &r.signals {
            self.bytes(signal.name.as_bytes());
            self.types(&signal.types, child);
        }
    }

    fn types(&mut self, types: &[TypeSpec], child: &mut impl FnMut(&TypeSpec) -> u64) {
        self.number(types.len() as u64);
        for t in types {
            self.number(child(t))
        }
    }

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
