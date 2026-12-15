//! FIXT 1.1: the session messages and the standard header and trailer shared
//! by the FIX 5.x application crates (`fix50`, `fix50sp1`, `fix50sp2`).
//!
//! [`Message`] here holds session messages only; each application crate has a
//! `Message` with its own application messages too.

include!(concat!(env!("OUT_DIR"), "/fixt11.rs"));
