use crate::cursor::Truncated;
use std::{error::Error, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// The cursor ran out of bytes while reading a header or message body.
    Truncated(Truncated),

    /// The framed byte slice length did not match 11 + T::BODY_LEN for a known message type.
    LengthMismatch {
        message_type: u8,
        expected: usize,
        actual: usize,
    },

    /// Side byte in Add Order ('A' or 'F') was neither b'B' nor b'S'.
    InvalidSide(u8),

    /// Printable byte in Order Executed With Price ('C') was neither b'Y' nor b'N'.
    InvalidPrintable(u8),
}

impl Error for DecodeError {}

impl From<Truncated> for DecodeError {
    fn from(err: Truncated) -> Self {
        DecodeError::Truncated(err)
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Truncated(t) => t.fmt(f),
            DecodeError::LengthMismatch {
                message_type,
                expected,
                actual,
            } => {
                write!(
                    f,
                    "length mismatch for ITCH message '{}': expected {} bytes, got {}",
                    *message_type as char, expected, actual
                )
            }
            DecodeError::InvalidSide(byte) => {
                write!(f, "invalid side byte: {:#04x} ('{}')", byte, *byte as char)
            }
            DecodeError::InvalidPrintable(byte) => {
                write!(
                    f,
                    "invalid printable byte: {:#04x} ('{}')",
                    byte, *byte as char
                )
            }
        }
    }
}
