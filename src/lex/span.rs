//! Represent source positions and spans and convert byte ranges into line and column locations.

use std::fmt;
use std::ops::Range;

/// A one-based source position plus its zero-based byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourcePosition {
    pub line: usize,
    pub column: usize,
    pub offset: usize,
}

/// The half-open source range occupied by a token or syntax item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceSpan {
    pub start: SourcePosition,
    pub end: SourcePosition,
}

impl SourceSpan {
    /// Convert a byte range into a source span with line and column positions.
    pub fn from_byte_range(source: &str, range: Range<usize>) -> Self {
        Self {
            start: position_at(source, range.start),
            end: position_at(source, range.end),
        }
    }

    /// Return the smallest span that contains both this span and the other span.
    pub fn cover(self, other: Self) -> Self {
        let start = if self.start.offset <= other.start.offset {
            self.start
        } else {
            other.start
        };
        let end = if self.end.offset >= other.end.offset {
            self.end
        } else {
            other.end
        };
        Self { start, end }
    }
}

impl fmt::Display for SourceSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.start.line == self.end.line {
            write!(
                f,
                "line {}, columns {}-{}",
                self.start.line, self.start.column, self.end.column
            )
        } else {
            write!(
                f,
                "line {}, column {} to line {}, column {}",
                self.start.line, self.start.column, self.end.line, self.end.column
            )
        }
    }
}

/// Convert a byte offset into a line and column position within the source text.
fn position_at(source: &str, offset: usize) -> SourcePosition {
    let prefix = &source[..offset.min(source.len())];
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map_or(0, |index| index + 1);
    let column = prefix[line_start..].chars().count() + 1;
    SourcePosition {
        line,
        column,
        offset,
    }
}

#[cfg(test)]
mod tests {
    use super::{SourcePosition, SourceSpan};

    #[test]
    fn converts_byte_ranges_to_line_columns() {
        let span = SourceSpan::from_byte_range("one\ntwö", 4..8);
        assert_eq!(
            span.start,
            SourcePosition {
                line: 2,
                column: 1,
                offset: 4,
            }
        );
        assert_eq!(span.end.line, 2);
        assert_eq!(span.end.column, 4);
    }
}
