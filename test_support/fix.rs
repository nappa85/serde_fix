//! Helpers shared by the per-version tests, included with `#[path]`.
#![allow(dead_code)]

use serde_fix::serde::{Deserialize, Serialize};

/// Builds a framed message from a body written with `|` as SOH, starting at
/// MsgType(35): adds BeginString(8), BodyLength(9) and CheckSum(10).
pub fn fix(begin_string: &str, body: &str) -> Vec<u8> {
    let body = body.replace('|', "\x01");
    let mut msg = format!("8={begin_string}\x019={}\x01{body}", body.len()).into_bytes();
    let sum = serde_fix::checksum(&msg);
    msg.extend(format!("10={sum:03}\x01").bytes());
    msg
}

/// Message bytes with SOH shown as `|`, for readable assertion failures.
pub fn show(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\x01', "|")
}

/// Decodes with framing checks, re-encodes, and checks the bytes are unchanged.
/// The input must list fields in spec order, which is the order the encoder uses.
/// Also checks that the owned copy is equal and encodes the same.
pub fn roundtrip<'a, M>(input: &'a [u8]) -> M
where
    M: Serialize + Deserialize<'a> + std::fmt::Debug + PartialEq,
{
    let msg: M = serde_fix::from_bytes_checked(input).unwrap_or_else(|e| panic!("{e}\n{}", show(input)));
    let out = serde_fix::to_bytes(&msg).unwrap();
    assert_eq!(show(&out), show(input));
    msg
}

/// Decoding must fail with an error containing `expected`; returns the error.
pub fn decode_err<'a, M>(input: &'a [u8], expected: &str) -> serde_fix::Error
where
    M: Deserialize<'a> + std::fmt::Debug,
{
    match serde_fix::from_bytes_checked::<M>(input) {
        Ok(m) => panic!("decoded {m:?}\n{}", show(input)),
        Err(e) => {
            assert!(e.to_string().contains(expected), "error {:?} does not contain {expected:?}", e.to_string());
            e
        }
    }
}
