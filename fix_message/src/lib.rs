//! Any FIX message, from FIX 4.0 to FIX 5.0 SP2.
//!
//! [`Message`] picks the version from BeginString(8); on FIXT.1.1, [`Fixt`]
//! picks session or application messages from MsgType(35) and ApplVerID(1128)
//! (or the session's `DefaultApplVerID`, see
//! [`serde_fix::Deserializer::default_appl_ver_id`]).
//!
//! Each version is a feature (`fix40` … `fix44`, `fix50`, `fix50sp1`,
//! `fix50sp2`), all on by default: disable the ones you do not need to save
//! compile time.
//!
//! ```ignore
//! let msg: fix_message::Message = serde_fix::from_bytes_checked(&buf)?;
//! match msg {
//!     fix_message::Message::Fix44(fix44::Message::NewOrderSingle(order)) => { /* … */ }
//!     _ => {}
//! }
//! ```

#![warn(missing_docs)]

use std::fmt;
use std::marker::PhantomData;

use serde_fix::serde::de::{EnumAccess, Error as _, VariantAccess as _, Visitor};
use serde_fix::serde::{Deserialize, Deserializer, Serialize, Serializer};

#[cfg(feature = "fix40")]
pub use fix40;
#[cfg(feature = "fix41")]
pub use fix41;
#[cfg(feature = "fix42")]
pub use fix42;
#[cfg(feature = "fix43")]
pub use fix43;
#[cfg(feature = "fix44")]
pub use fix44;
#[cfg(feature = "fix50")]
pub use fix50;
#[cfg(feature = "fix50sp1")]
pub use fix50sp1;
#[cfg(feature = "fix50sp2")]
pub use fix50sp2;
#[cfg(any(feature = "fix50", feature = "fix50sp1", feature = "fix50sp2"))]
pub use fixt11;

/// Generates the version enum, its accessors and its serde impls.
macro_rules! versions {
    ($($(#[$cfg:meta])* $variant:ident($ty:ty) = $begin_string:literal,)*) => {
        /// Any FIX message, by BeginString(8).
        #[derive(Clone, Debug, PartialEq)]
        #[non_exhaustive]
        pub enum Message<'a> {
            $(
                $(#[$cfg])*
                #[doc = concat!("BeginString ", $begin_string, ".")]
                $variant($ty),
            )*
        }

        const BEGIN_STRINGS: &[&str] = &[$($(#[$cfg])* $begin_string,)*];

        impl<'a> Message<'a> {
            /// BeginString(8) of this message.
            pub fn begin_string(&self) -> &'static str {
                match self {
                    $($(#[$cfg])* Message::$variant(_) => $begin_string,)*
                }
            }

            /// MsgType(35) of this message.
            pub fn msg_type(&self) -> &'static str {
                match self {
                    $($(#[$cfg])* Message::$variant(m) => m.msg_type(),)*
                }
            }

            /// Copies every borrowed value, detaching the result from the input buffer.
            pub fn into_owned(self) -> Message<'static> {
                match self {
                    $($(#[$cfg])* Message::$variant(m) => Message::$variant(m.into_owned()),)*
                }
            }
        }

        impl Serialize for Message<'_> {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                let index = |begin_string| BEGIN_STRINGS
                    .iter()
                    .position(|b| *b == begin_string)
                    .and_then(|i| u32::try_from(i).ok())
                    .unwrap_or(0);
                match self {
                    $(
                        $(#[$cfg])*
                        Message::$variant(m) => {
                            s.serialize_newtype_variant(serde_fix::BEGIN_STRING_DISPATCH, index($begin_string), $begin_string, m)
                        }
                    )*
                }
            }
        }

        impl<'de: 'a, 'a> Deserialize<'de> for Message<'a> {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct V<'a>(PhantomData<Message<'a>>);
                impl<'de: 'a, 'a> Visitor<'de> for V<'a> {
                    type Value = Message<'a>;
                    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                        f.write_str("a FIX message")
                    }
                    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
                        let (begin_string, variant) = data.variant::<String>()?;
                        $(
                            $(#[$cfg])*
                            if begin_string == $begin_string {
                                return Ok(Message::$variant(variant.newtype_variant()?));
                            }
                        )*
                        let _ = variant;
                        Err(A::Error::custom(format!("BeginString(8) {begin_string:?} is not a supported version")))
                    }
                }
                d.deserialize_enum(serde_fix::BEGIN_STRING_DISPATCH, BEGIN_STRINGS, V(PhantomData))
            }
        }
    };
}

versions! {
    #[cfg(feature = "fix40")] Fix40(fix40::Message<'a>) = "FIX.4.0",
    #[cfg(feature = "fix41")] Fix41(fix41::Message<'a>) = "FIX.4.1",
    #[cfg(feature = "fix42")] Fix42(fix42::Message<'a>) = "FIX.4.2",
    #[cfg(feature = "fix43")] Fix43(fix43::Message<'a>) = "FIX.4.3",
    #[cfg(feature = "fix44")] Fix44(fix44::Message<'a>) = "FIX.4.4",
    #[cfg(any(feature = "fix50", feature = "fix50sp1", feature = "fix50sp2"))] Fixt11(Fixt<'a>) = "FIXT.1.1",
}

#[cfg(any(feature = "fix50", feature = "fix50sp1", feature = "fix50sp2"))]
mod fixt {
    use super::*;

    /// A FIXT.1.1 message: a session message, or an application message of the
    /// version given by ApplVerID(1128) or the session's `DefaultApplVerID`.
    #[derive(Clone, Debug, PartialEq)]
    #[non_exhaustive]
    pub enum Fixt<'a> {
        /// A session message.
        Session(fixt11::session::Message<'a>),
        /// A FIX 5.0 application message (`ApplVerID` 7).
        #[cfg(feature = "fix50")]
        Fix50(fix50::app::Message<'a>),
        /// A FIX 5.0 SP1 application message (`ApplVerID` 8).
        #[cfg(feature = "fix50sp1")]
        Fix50Sp1(fix50sp1::app::Message<'a>),
        /// A FIX 5.0 SP2 application message (`ApplVerID` 9).
        #[cfg(feature = "fix50sp2")]
        Fix50Sp2(fix50sp2::app::Message<'a>),
    }

    impl<'a> Fixt<'a> {
        /// The standard header, shared by every FIXT.1.1 message.
        #[must_use]
        pub fn header(&self) -> &fixt11::session::components::StandardHeader<'a> {
            match self {
                Fixt::Session(m) => m.header(),
                #[cfg(feature = "fix50")]
                Fixt::Fix50(m) => m.header(),
                #[cfg(feature = "fix50sp1")]
                Fixt::Fix50Sp1(m) => m.header(),
                #[cfg(feature = "fix50sp2")]
                Fixt::Fix50Sp2(m) => m.header(),
            }
        }

        /// MsgType(35) of this message.
        #[must_use]
        pub fn msg_type(&self) -> &'static str {
            match self {
                Fixt::Session(m) => m.msg_type(),
                #[cfg(feature = "fix50")]
                Fixt::Fix50(m) => m.msg_type(),
                #[cfg(feature = "fix50sp1")]
                Fixt::Fix50Sp1(m) => m.msg_type(),
                #[cfg(feature = "fix50sp2")]
                Fixt::Fix50Sp2(m) => m.msg_type(),
            }
        }

        /// Copies every borrowed value, detaching the result from the input buffer.
        #[must_use]
        pub fn into_owned(self) -> Fixt<'static> {
            match self {
                Fixt::Session(m) => Fixt::Session(m.into_owned()),
                #[cfg(feature = "fix50")]
                Fixt::Fix50(m) => Fixt::Fix50(m.into_owned()),
                #[cfg(feature = "fix50sp1")]
                Fixt::Fix50Sp1(m) => Fixt::Fix50Sp1(m.into_owned()),
                #[cfg(feature = "fix50sp2")]
                Fixt::Fix50Sp2(m) => Fixt::Fix50Sp2(m.into_owned()),
            }
        }
    }

    impl Serialize for Fixt<'_> {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            let dispatch = serde_fix::APPL_VER_ID_DISPATCH;
            match self {
                Fixt::Session(m) => s.serialize_newtype_variant(dispatch, 0, "", m),
                #[cfg(feature = "fix50")]
                Fixt::Fix50(m) => s.serialize_newtype_variant(dispatch, 1, fix50::APPL_VER_ID_VALUE, m),
                #[cfg(feature = "fix50sp1")]
                Fixt::Fix50Sp1(m) => s.serialize_newtype_variant(dispatch, 2, fix50sp1::APPL_VER_ID_VALUE, m),
                #[cfg(feature = "fix50sp2")]
                Fixt::Fix50Sp2(m) => s.serialize_newtype_variant(dispatch, 3, fix50sp2::APPL_VER_ID_VALUE, m),
            }
        }
    }

    impl<'de: 'a, 'a> Deserialize<'de> for Fixt<'a> {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V<'a>(PhantomData<Fixt<'a>>);
            impl<'de: 'a, 'a> Visitor<'de> for V<'a> {
                type Value = Fixt<'a>;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str("a FIXT.1.1 message")
                }
                fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
                    let ((msg_type, appl_ver_id), variant) = data.variant_seed(serde_fix::__private::ApplVerKey)?;
                    if fixt11::session::Message::MSG_TYPES.contains(&msg_type.as_str()) {
                        return Ok(Fixt::Session(variant.newtype_variant()?));
                    }
                    match appl_ver_id.as_str() {
                        #[cfg(feature = "fix50")]
                        fix50::APPL_VER_ID_VALUE => Ok(Fixt::Fix50(variant.newtype_variant()?)),
                        #[cfg(feature = "fix50sp1")]
                        fix50sp1::APPL_VER_ID_VALUE => Ok(Fixt::Fix50Sp1(variant.newtype_variant()?)),
                        #[cfg(feature = "fix50sp2")]
                        fix50sp2::APPL_VER_ID_VALUE => Ok(Fixt::Fix50Sp2(variant.newtype_variant()?)),
                        "" => Err(A::Error::custom(format!(
                            "MsgType(35) {msg_type:?} is not a session message, and there is no ApplVerID(1128) nor DefaultApplVerID"
                        ))),
                        other => Err(A::Error::custom(format!("ApplVerID {other:?} is not supported"))),
                    }
                }
            }
            d.deserialize_enum(serde_fix::APPL_VER_ID_DISPATCH, &[], V(PhantomData))
        }
    }
}

#[cfg(any(feature = "fix50", feature = "fix50sp1", feature = "fix50sp2"))]
pub use fixt::Fixt;
