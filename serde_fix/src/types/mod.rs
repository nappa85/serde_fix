//! FIX data types that do not map directly onto a Rust primitive.

mod codes;
mod month_year;
mod raw;
mod time;

pub use codes::{Country, Currency, Exchange, Language};
pub use month_year::MonthYear;
pub use raw::{MultipleStrings, MultipleValues, RawData};
pub use time::{LocalMktDate, LocalMktTime, TzTimeOnly, TzTimestamp, UtcDateOnly, UtcTimeOnly, UtcTimestamp};

use std::fmt;

/// A value that does not have the format of its FIX type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseValueError {
    what: &'static str,
    reason: &'static str,
}

impl ParseValueError {
    pub(crate) const fn new(what: &'static str, reason: &'static str) -> Self {
        ParseValueError { what, reason }
    }
}

impl fmt::Display for ParseValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid {}: {}", self.what, self.reason)
    }
}

impl std::error::Error for ParseValueError {}

/// `Serialize` with `Display` and `Deserialize` with `FromStr`, for types whose
/// FIX form is a string.
macro_rules! string_serde {
    ($ty:ty, $expecting:expr) => {
        impl serde::Serialize for $ty {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }

        impl<'de> serde::Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct V;
                impl serde::de::Visitor<'_> for V {
                    type Value = $ty;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str($expecting)
                    }
                    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<$ty, E> {
                        v.parse().map_err(|_| E::invalid_value(serde::de::Unexpected::Str(v), &self))
                    }
                }
                d.deserialize_str(V)
            }
        }
    };
}
pub(crate) use string_serde;
