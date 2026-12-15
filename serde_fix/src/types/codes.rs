//! ISO codes: currency, country, exchange, language.
//!
//! Stored inline and checked for shape only (length and characters), not
//! against the ISO lists: codes are added over time, and a counterparty using a
//! new one should not make messages undecodable.

use std::fmt;
use std::str::FromStr;

use super::{ParseValueError, string_serde};

const fn upper(c: u8) -> bool {
    c.is_ascii_uppercase()
}

const fn upper_or_digit(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

const fn lower(c: u8) -> bool {
    c.is_ascii_lowercase()
}

macro_rules! code {
    ($(#[$doc:meta])* $ty:ident, $what:literal, $min:literal..=$max:literal, $valid:ident, $reason:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $ty {
            bytes: [u8; $max],
            len: u8,
        }

        impl $ty {
            #[doc = concat!("Checks and wraps a ", $what, ".")]
            ///
            /// # Errors
            ///
            /// When `code` does not have the code's length and characters.
            #[allow(clippy::cast_possible_truncation, reason = "the length is checked to be at most 4")]
            pub const fn new(code: &str) -> Result<Self, ParseValueError> {
                let b = code.as_bytes();
                if b.len() < $min || b.len() > $max {
                    return Err(ParseValueError::new($what, $reason));
                }
                let mut bytes = [0u8; $max];
                let mut i = 0;
                while i < b.len() {
                    if !$valid(b[i]) {
                        return Err(ParseValueError::new($what, $reason));
                    }
                    bytes[i] = b[i];
                    i += 1;
                }
                Ok($ty { bytes, len: b.len() as u8 })
            }

            /// The code.
            pub fn as_str(&self) -> &str {
                // Only ASCII bytes are accepted by `new`.
                std::str::from_utf8(&self.bytes[..usize::from(self.len)]).expect("ASCII")
            }
        }

        impl FromStr for $ty {
            type Err = ParseValueError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                $ty::new(s)
            }
        }

        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl fmt::Debug for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({:?})", stringify!($ty), self.as_str())
            }
        }

        string_serde!($ty, concat!("a ", $what));
    };
}

code!(
    /// `Currency`: ISO 4217 code, three upper-case letters, e.g. `USD`.
    Currency,
    "Currency",
    3..=3,
    upper,
    "expected three upper-case letters (ISO 4217)"
);
code!(
    /// `Country`: ISO 3166-1 alpha-2 code, two upper-case letters, e.g. `US`.
    Country,
    "Country",
    2..=2,
    upper,
    "expected two upper-case letters (ISO 3166-1)"
);
code!(
    /// `Exchange`: ISO 10383 MIC, e.g. `XNYS`. Older FIX versions also use
    /// shorter codes, so one to four upper-case letters or digits are accepted.
    Exchange,
    "Exchange",
    1..=4,
    upper_or_digit,
    "expected 1 to 4 upper-case letters or digits (ISO 10383)"
);
code!(
    /// `Language`: ISO 639-1 code, two lower-case letters, e.g. `en`.
    Language,
    "Language",
    2..=2,
    lower,
    "expected two lower-case letters (ISO 639-1)"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        const EUR: Currency = match Currency::new("EUR") {
            Ok(c) => c,
            Err(_) => panic!(),
        };
        assert_eq!(Currency::new("USD").unwrap().as_str(), "USD");
        assert!(Currency::new("usd").is_err());
        assert!(Currency::new("US").is_err());
        assert_eq!(Country::new("IT").unwrap().to_string(), "IT");
        assert_eq!(Exchange::new("XNYS").unwrap().as_str(), "XNYS");
        assert_eq!(Exchange::new("N").unwrap().as_str(), "N");
        assert!(Exchange::new("XNYSE").is_err());
        assert_eq!(Language::new("en").unwrap().as_str(), "en");
        assert_eq!(format!("{EUR:?}"), "Currency(\"EUR\")");
    }
}
