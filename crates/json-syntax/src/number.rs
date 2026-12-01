//! A number as an `Int` reads it.

/// Why a number is not an `Int`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotAnInt {
    /// The number was written with a point or an exponent, which writes an amount and not a whole
    /// number, whatever amount it is: `1.0` and `1e0` are not `1`. Raoh's decoder of a `long` says
    /// this as a mismatch of type.
    WrittenAsAnAmount,
    /// A whole number past what sixty-four bits hold, which Raoh's decoder of a `long` says as a
    /// mismatch of its range.
    OutOfRange,
}

/// The `Int` a number writes, as a [`crate::Event::Number`] holds it.
///
/// How it was written is asked before how large it is, which is the order Raoh's decoder asks in:
/// `9223372036854775809.0` is an amount, and is refused as one, not as a whole number too large.
///
/// `written` is a number as JSON writes one, which is what the reader answers; text that is not
/// one is answered for as an amount.
pub fn integer(written: &[u8]) -> Result<i64, NotAnInt> {
    let (negative, digits) = match written.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, written),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(NotAnInt::WrittenAsAnAmount);
    }
    let mut magnitude: u64 = 0;
    for &digit in digits {
        magnitude = magnitude
            .checked_mul(10)
            .and_then(|it| it.checked_add(u64::from(digit - b'0')))
            .ok_or(NotAnInt::OutOfRange)?;
    }
    if negative {
        0i64.checked_sub_unsigned(magnitude)
    } else {
        i64::try_from(magnitude).ok()
    }
    .ok_or(NotAnInt::OutOfRange)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_an_int_where_it_writes_a_whole_number_sixty_four_bits_hold() {
        for (written, read) in [
            ("0", Ok(0)),
            ("-0", Ok(0)),
            ("42", Ok(42)),
            ("-42", Ok(-42)),
            ("9223372036854775807", Ok(i64::MAX)),
            ("-9223372036854775808", Ok(i64::MIN)),
            ("9223372036854775808", Err(NotAnInt::OutOfRange)),
            ("-9223372036854775809", Err(NotAnInt::OutOfRange)),
            ("123456789012345678901234567890", Err(NotAnInt::OutOfRange)),
            ("1.0", Err(NotAnInt::WrittenAsAnAmount)),
            ("1e0", Err(NotAnInt::WrittenAsAnAmount)),
            ("-1E+2", Err(NotAnInt::WrittenAsAnAmount)),
            // How it was written is asked first, however far past the range the digits before the
            // point already are.
            ("9223372036854775809.0", Err(NotAnInt::WrittenAsAnAmount)),
            (
                "123456789012345678901234567890e0",
                Err(NotAnInt::WrittenAsAnAmount),
            ),
        ] {
            assert_eq!(integer(written.as_bytes()), read, "{written}");
        }
    }
}
