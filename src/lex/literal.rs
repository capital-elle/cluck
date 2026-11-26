//! The values of real, char, and string literals.
//!
//! A CLU char is one byte and a CLU string is a sequence of chars, so these
//! types hold bytes rather than Rust `char`s or UTF-8 text. Both `Display` and
//! `Debug` show the value as CLU source, with escapes for any byte that is not
//! printing ASCII, so diagnostics and snapshots stay readable.

use std::fmt;
use std::sync::Arc;

/// The value of a real literal, along with whether its significand had any nonzero digit before
/// rounding to `f64` (so a literal such as `1e-400` that rounds all the way to `0.0` stays
/// distinct from an actual zero literal).
#[derive(Clone, Copy, PartialEq)]
pub struct CluReal {
    pub value: f64,
    pub nonzero_significand: bool,
}

impl fmt::Display for CluReal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.value)
    }
}

impl fmt::Debug for CluReal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Debug::fmt(&self.value, f)
    }
}

/// The value of a char literal: one byte.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CluChar(pub u8);

/// The value of a string literal: a shared, immutable sequence of bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct CluString(pub Arc<[u8]>);

impl From<Vec<u8>> for CluString {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Arc::from(bytes))
    }
}

impl From<&[u8]> for CluString {
    fn from(bytes: &[u8]) -> Self {
        Self(Arc::from(bytes))
    }
}

impl fmt::Display for CluChar {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("'")?;
        write_escaped(f, self.0, b'\'')?;
        f.write_str("'")
    }
}

impl fmt::Debug for CluChar {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for CluString {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("\"")?;
        for &byte in self.0.iter() {
            write_escaped(f, byte, b'"')?;
        }
        f.write_str("\"")
    }
}

impl fmt::Debug for CluString {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Write `byte` as it would appear inside a CLU literal delimited by `quote`.
fn write_escaped(f: &mut fmt::Formatter, byte: u8, quote: u8) -> fmt::Result {
    match byte {
        b'\\' => f.write_str("\\\\"),
        b'\n' => f.write_str("\\n"),
        b'\t' => f.write_str("\\t"),
        b'\x0C' => f.write_str("\\p"),
        b'\x08' => f.write_str("\\b"),
        b'\r' => f.write_str("\\r"),
        b'\x0B' => f.write_str("\\v"),
        _ if byte == quote => write!(f, "\\{}", char::from(byte)),
        b' '..=b'~' => write!(f, "{}", char::from(byte)),
        _ => write!(f, "\\{byte:03o}"),
    }
}
