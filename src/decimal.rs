//! Decimal input shared by source literals and constant evaluation of `real$parse`.

use std::sync::LazyLock;

/// A real literal's rounded value or the range error determined before rounding.
#[derive(Clone, Copy, PartialEq)]
pub enum CluReal {
    Value(f64),
    Overflow,
    Underflow,
}

impl CluReal {
    /// Parse an unsigned real or integer literal. Only malformed input returns `None`.
    pub(crate) fn parse_unsigned(bytes: &[u8]) -> Option<Self> {
        static MAX: LazyLock<Decimal> = LazyLock::new(|| Decimal::bound(f64::MAX));
        static MIN: LazyLock<Decimal> = LazyLock::new(|| Decimal::bound(f64::MIN_POSITIVE));

        let exact = Decimal::of_literal(bytes)?;
        Some(if exact.digits.is_empty() {
            Self::Value(0.0)
        } else if exact > *MAX {
            Self::Overflow
        } else if exact < *MIN {
            Self::Underflow
        } else {
            Self::Value(exact.to_real()?)
        })
    }
}

/// The exact value of a positive decimal number. Fields are compared in order, so for two
/// nonzero numbers the one with the higher order is larger, and digits break a tie.
#[derive(PartialEq, PartialOrd)]
struct Decimal {
    /// The power of ten of the first digit: the exponent in standard form.
    order: i64,
    /// The significant digits, with no leading or trailing zeros. Empty for zero.
    digits: Vec<u8>,
}

impl Decimal {
    fn bound(value: f64) -> Self {
        // Every finite binary64 value has at most 767 significant decimal digits.
        let exact = format!("{value:.1100e}");
        Self::of_literal(exact.as_bytes()).expect("positive finite decimal bound")
    }

    /// The exact value of an unsigned real or integer literal, or `None` if `bytes` isn't one.
    fn of_literal(bytes: &[u8]) -> Option<Decimal> {
        let (mantissa, exponent) = match bytes.iter().position(|&b| b == b'e' || b == b'E') {
            Some(mark) => (&bytes[..mark], Some(&bytes[mark + 1..])),
            None => (bytes, None),
        };
        let (whole, fraction) = match mantissa.iter().position(|&b| b == b'.') {
            Some(period) => (&mantissa[..period], &mantissa[period + 1..]),
            None => (mantissa, &[][..]),
        };
        let all_digits = |part: &[u8]| part.iter().all(u8::is_ascii_digit);
        if whole.len() + fraction.len() == 0 || !all_digits(whole) || !all_digits(fraction) {
            return None;
        }
        let exponent = match exponent {
            Some(exponent) => literal_exponent(exponent)?,
            None => 0,
        };
        let digits = whole.iter().chain(fraction).copied();
        let leading_zeros = digits.clone().take_while(|&b| b == b'0').count();
        let trailing_zeros = digits.clone().rev().take_while(|&b| b == b'0').count();
        let digits: Vec<u8> = digits
            .take(whole.len() + fraction.len() - trailing_zeros)
            .skip(leading_zeros)
            .collect();
        // The string's length bounds the first digit's place, so only the exponent can saturate.
        let place = whole.len() as i64 - 1 - leading_zeros as i64;
        let order = if digits.is_empty() {
            0
        } else {
            place.saturating_add(exponent)
        };
        Some(Decimal { order, digits })
    }

    /// Round a nonzero decimal to the nearest real. Rust's parser saturates the exponent of a
    /// literal with a very long mantissa, so the digits are read back at their own order.
    fn to_real(&self) -> Option<f64> {
        let (first, rest) = self.digits.split_first()?;
        let rest = std::str::from_utf8(rest).ok()?;
        format!("{}.{rest}e{}", char::from(*first), self.order)
            .parse()
            .ok()
    }
}

/// A literal's exponent, saturated far beyond the range of reals, or `None` if it isn't one.
fn literal_exponent(bytes: &[u8]) -> Option<i64> {
    let (negative, digits) = split_sign(bytes);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let magnitude = digits.iter().fold(0i64, |magnitude, &digit| {
        magnitude
            .saturating_mul(10)
            .saturating_add(i64::from(digit - b'0'))
    });
    Some(if negative { -magnitude } else { magnitude })
}

pub(crate) fn split_sign(bytes: &[u8]) -> (bool, &[u8]) {
    match bytes {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, bytes),
    }
}
