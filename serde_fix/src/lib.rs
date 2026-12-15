//! FIX tag=value encoding for serde, where the schema is carried by the types.
//!
//! This crate is the format: [`from_bytes`] / [`to_bytes`] and the FIX data
//! types ([`UtcTimestamp`], [`Currency`], [`RawData`], …). The message types
//! are generated at build time from a `QuickFIX` XML spec by `fix_codegen`, or
//! come ready-made in the `fix40` … `fix44` and `fixt11` crates.
//!
//! ```ignore
//! let msg: fix44::Message = serde_fix::from_bytes_checked(&buf)?;
//! if let fix44::Message::NewOrderSingle(order) = &msg {
//!     println!("{} {:?}", order.cl_ord_id, order.side);
//! }
//! let bytes = serde_fix::to_bytes(&msg)?; // BodyLength and CheckSum computed
//! ```
//!
//! # How the format finds group boundaries
//!
//! There is no dictionary in this crate. A record (message or group entry)
//! calls `deserialize_struct` with the list of tags it declares, and a
//! repeating group is a sequence of entry records. An entry ends at the first
//! tag it has already read, or that an enclosing record declares; the first
//! tag of an entry must be the group's delimiter.
//!
//! Conventions the generated types follow:
//! * a record's serde field names are its tag numbers, its components' tags
//!   included, and a group entry lists its delimiter first;
//! * a repeating group is a sequence keyed on its `NumInGroup` tag;
//! * a length-prefixed field is a [`RawData<TAG>`] keyed on its length tag;
//! * a message enum's serde name is its `BeginString`, its variants are `MsgTypes`.

#![warn(unused_extern_crates, missing_docs)]

mod de;
mod error;
mod ser;
mod types;

#[doc(hidden)]
pub mod __private;

pub use de::{Deserializer, check_framing, from_bytes, from_bytes_checked};
pub use error::{Error, ErrorKind, Result};
pub use ser::{Serializer, to_bytes, value_to_string};
pub use types::*;

/// The date-time library behind the FIX time types.
pub use jiff;
/// Fixed-point decimal used for FIX PRICE, QTY, AMT, PERCENTAGE, FLOAT, PRICEOFFSET.
pub use rust_decimal::Decimal;

#[doc(hidden)]
pub use serde;

pub(crate) const SOH: u8 = 0x01;

/// serde name [`RawData`] uses to ask the format for length-prefixed data.
pub(crate) const RAW_DATA: &str = "$serde_fix::RawData";

/// serde name of an enum whose variant is the message's BeginString(8).
#[doc(hidden)]
pub const BEGIN_STRING_DISPATCH: &str = "$serde_fix::BeginString";

/// serde name of an enum whose variant is `MsgType<SOH>ApplVerID`, the
/// ApplVerID coming from tag 1128 or from the session's DefaultApplVerID.
#[doc(hidden)]
pub const APPL_VER_ID_DISPATCH: &str = "$serde_fix::ApplVerID";

/// Length tags of every length-prefixed (DATA, XMLDATA) field in the FIX
/// specs, sorted. Lets the format step over their data, which may contain SOH,
/// when it scans ahead for `MsgType` or `ApplVerID`.
pub(crate) const STANDARD_LENGTH_TAGS: &[u32] = &[
    90, 93, 95, 212, 348, 350, 352, 354, 356, 358, 360, 362, 364, 445, 618, 621, 1184, 1277, 1280, 1282, 1397, 1401,
    1403, 1468, 1525, 1578, 1620, 1664, 1678, 1733, 1871, 1874, 2072, 2074, 2111, 2179, 2287, 2351, 2372, 2481, 2494,
    2522, 2637, 2651, 2665, 2715, 2718, 2721, 2797, 2802, 2809, 2815, 40004, 40008, 40978, 40980, 40982, 40984, 40986,
    40988, 41083, 41101, 41107, 41256, 41320, 41324, 41458, 41476, 41482, 41653, 41710, 41806, 41811, 41873, 41969,
    42025, 42171, 42451, 42652, 42947, 43109, 43110, 43111,
];

/// Checksum as defined by FIX: sum of bytes modulo 256.
#[must_use]
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |acc, b| acc.wrapping_add(*b))
}

#[cfg(test)]
mod tests {
    #[test]
    fn standard_length_tags_are_sorted() {
        assert!(super::STANDARD_LENGTH_TAGS.windows(2).all(|w| w[0] < w[1]));
    }
}
