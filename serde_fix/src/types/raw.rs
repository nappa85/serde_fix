use std::borrow::Cow;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, Deserialize, Deserializer, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeTupleStruct, Serializer};

use crate::__private::IntoOwned;
use crate::RAW_DATA;

/// Length-prefixed data (FIX types `DATA` and `XMLDATA`), stored under the tag `TAG`.
///
/// The record field holding it is keyed on the *length* tag (e.g. 95 for
/// RawData(96)): the format reads the length, then exactly that many bytes,
/// which may contain SOH. Decoding borrows the bytes from the input.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct RawData<'a, const TAG: u32>(pub Cow<'a, [u8]>);

impl<const TAG: u32> RawData<'_, TAG> {
    /// The data tag.
    pub const TAG: u32 = TAG;

    /// The data.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl<const TAG: u32> From<Vec<u8>> for RawData<'_, TAG> {
    fn from(v: Vec<u8>) -> Self {
        RawData(Cow::Owned(v))
    }
}

impl<'a, const TAG: u32> From<&'a [u8]> for RawData<'a, TAG> {
    fn from(v: &'a [u8]) -> Self {
        RawData(Cow::Borrowed(v))
    }
}

impl<const TAG: u32> IntoOwned for RawData<'_, TAG> {
    type Owned = RawData<'static, TAG>;
    fn into_owned(self) -> Self::Owned {
        RawData(Cow::Owned(self.0.into_owned()))
    }
}

impl<const TAG: u32> fmt::Debug for RawData<'_, TAG> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RawData<{TAG}>({:?})", String::from_utf8_lossy(&self.0))
    }
}

struct Bytes<'a>(&'a [u8]);

impl Serialize for Bytes<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(self.0)
    }
}

struct CowBytes<'a>(Cow<'a, [u8]>);

impl<'de: 'a, 'a> Deserialize<'de> for CowBytes<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<'a>(PhantomData<&'a ()>);
        impl<'de: 'a, 'a> Visitor<'de> for V<'a> {
            type Value = CowBytes<'a>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bytes")
            }
            fn visit_borrowed_bytes<E: de::Error>(self, v: &'de [u8]) -> Result<Self::Value, E> {
                Ok(CowBytes(Cow::Borrowed(v)))
            }
            fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                Ok(CowBytes(Cow::Owned(v.to_vec())))
            }
            fn visit_borrowed_str<E: de::Error>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(CowBytes(Cow::Borrowed(v.as_bytes())))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(CowBytes(Cow::Owned(v.as_bytes().to_vec())))
            }
            // Self-describing formats may encode bytes as a sequence of numbers.
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut v = Vec::new();
                while let Some(b) = seq.next_element()? {
                    v.push(b);
                }
                Ok(CowBytes(Cow::Owned(v)))
            }
        }
        d.deserialize_bytes(V(PhantomData))
    }
}

impl<const TAG: u32> Serialize for RawData<'_, TAG> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut t = s.serialize_tuple_struct(RAW_DATA, 2)?;
        t.serialize_field(&TAG)?;
        t.serialize_field(&Bytes(&self.0))?;
        t.end()
    }
}

impl<'de: 'a, 'a, const TAG: u32> Deserialize<'de> for RawData<'a, TAG> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<'a, const TAG: u32>(PhantomData<&'a ()>);
        impl<'de: 'a, 'a, const TAG: u32> Visitor<'de> for V<'a, TAG> {
            type Value = RawData<'a, TAG>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "length-prefixed data in tag {TAG}")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let tag: u32 = seq.next_element()?.ok_or_else(|| de::Error::invalid_length(0, &self))?;
                if tag != TAG {
                    return Err(de::Error::custom(format!(
                        "expected data tag {TAG} after its length, found tag {tag}"
                    )));
                }
                let CowBytes(data) = seq.next_element()?.ok_or_else(|| de::Error::invalid_length(1, &self))?;
                Ok(RawData(data))
            }
        }
        d.deserialize_tuple_struct(RAW_DATA, 2, V::<TAG>(PhantomData))
    }
}

/// Space-separated enumerated values (FIX types `MULTIPLEVALUESTRING`,
/// `MULTIPLECHARVALUE`, `MULTIPLESTRINGVALUE` with listed values).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MultipleValues<T>(pub Vec<T>);

impl<T> From<Vec<T>> for MultipleValues<T> {
    fn from(v: Vec<T>) -> Self {
        MultipleValues(v)
    }
}

impl<T: Serialize> Serialize for MultipleValues<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.0.is_empty() {
            return Err(serde::ser::Error::custom("a multiple-value field needs at least one value"));
        }
        let mut joined = String::new();
        for (i, v) in self.0.iter().enumerate() {
            if i > 0 {
                joined.push(' ');
            }
            joined += &crate::value_to_string(v).map_err(serde::ser::Error::custom)?;
        }
        s.serialize_str(&joined)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for MultipleValues<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = MultipleValues<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("space-separated values")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                v.split(' ')
                    .map(|part| T::deserialize(de::value::StrDeserializer::<E>::new(part)))
                    .collect::<Result<_, _>>()
                    .map(MultipleValues)
            }
        }
        d.deserialize_str(V(PhantomData))
    }
}

/// Space-separated free-form strings (FIX `MULTIPLESTRINGVALUE` without listed
/// values). Kept as the original text, borrowed from the input.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MultipleStrings<'a>(pub Cow<'a, str>);

impl MultipleStrings<'_> {
    /// The individual values.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.split(' ')
    }
}

impl<'a> FromIterator<&'a str> for MultipleStrings<'static> {
    fn from_iter<I: IntoIterator<Item = &'a str>>(iter: I) -> Self {
        MultipleStrings(Cow::Owned(iter.into_iter().collect::<Vec<_>>().join(" ")))
    }
}

impl IntoOwned for MultipleStrings<'_> {
    type Owned = MultipleStrings<'static>;
    fn into_owned(self) -> Self::Owned {
        MultipleStrings(Cow::Owned(self.0.into_owned()))
    }
}

impl Serialize for MultipleStrings<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for MultipleStrings<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        crate::__private::BorrowStr(PhantomData).deserialize(d).map(MultipleStrings)
    }
}

use serde::de::DeserializeSeed as _;
