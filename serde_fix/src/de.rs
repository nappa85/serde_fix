//! Deserialization.
//!
//! Two deserializers share one cursor over the input:
//! * `&mut Deserializer` reads *records*: a whole message (`deserialize_struct`
//!   at depth 1, or `deserialize_enum` to dispatch on `MsgType`), or one group
//!   entry (`deserialize_struct` at depth > 1);
//! * [`ValueDe`] reads the value of the field whose tag was just yielded as a
//!   map key: a scalar, a repeating group (`deserialize_seq`) or raw data.

use serde::de::{
    self, DeserializeSeed, IntoDeserializer, Visitor,
    value::{BorrowedBytesDeserializer, BorrowedStrDeserializer, U32Deserializer},
};

use crate::error::{Error, ErrorKind, Result};
use crate::{APPL_VER_ID_DISPATCH, BEGIN_STRING_DISPATCH, RAW_DATA, SOH};

/// Tags handled by the format rather than by the message types.
const FRAMING_TAGS: [&str; 4] = ["8", "9", "35", "10"];

/// Decodes a message. No framing checks: see [`from_bytes_checked`].
///
/// # Errors
///
/// When the input is not a valid value of `T`; [`Error::kind`] says why.
pub fn from_bytes<'de, T: de::Deserialize<'de>>(input: &'de [u8]) -> Result<T> {
    let mut de = Deserializer::new(input);
    let value = T::deserialize(&mut de)?;
    de.end()?;
    Ok(value)
}

/// Checks BeginString(8), BodyLength(9) and CheckSum(10), then decodes.
///
/// # Errors
///
/// As [`check_framing`], then as [`from_bytes`].
pub fn from_bytes_checked<'de, T: de::Deserialize<'de>>(input: &'de [u8]) -> Result<T> {
    check_framing(input)?;
    from_bytes(input)
}

/// Checks that `input` is exactly one message: BeginString(8) first,
/// BodyLength(9) second and matching, CheckSum(10) last and matching.
///
/// # Errors
///
/// [`ErrorKind::BeginString`], [`ErrorKind::BodyLength`] or
/// [`ErrorKind::CheckSum`] for the failing check, [`ErrorKind::Malformed`]
/// when the input is not a sequence of `tag=value` fields.
pub fn check_framing(input: &[u8]) -> Result<()> {
    let mut de = Deserializer::new(input);
    let mut expect = |tag: &str, kind: ErrorKind| -> Result<&[u8]> {
        match de.peek_tag()? {
            Some((t, start)) if t == tag => {
                de.pos = start;
                de.read_value()
            }
            Some((t, _)) => Err(Error::at(kind, format!("expected tag {tag}, found tag {t}"), de.pos)),
            None => Err(Error::at(kind, format!("expected tag {tag}, reached end of input"), de.pos)),
        }
    };
    expect("8", ErrorKind::BeginString)?;
    let body_len: usize = parse_ascii(expect("9", ErrorKind::BodyLength)?)
        .ok_or_else(|| Error::new(ErrorKind::BodyLength, "BodyLength(9) is not a number"))?;
    let body_start = de.pos;
    let trailer = body_start.checked_add(body_len).and_then(|end| input.get(end..)).ok_or_else(|| {
        Error::new(ErrorKind::BodyLength, format!("BodyLength(9) is {body_len} but the message is shorter"))
    })?;
    let body_end = input.len() - trailer.len();
    if trailer.len() != 7 || !trailer.starts_with(b"10=") || trailer[6] != SOH {
        return Err(Error::at(ErrorKind::BodyLength, "BodyLength(9) does not end where CheckSum(10) starts", body_end));
    }
    let declared: u32 = parse_ascii(&trailer[3..6])
        .ok_or_else(|| Error::at(ErrorKind::CheckSum, "CheckSum(10) is not a number", body_end))?;
    let actual = crate::checksum(&input[..body_end]);
    if declared != u32::from(actual) {
        return Err(Error::at(
            ErrorKind::CheckSum,
            format!("CheckSum(10) is {declared:03}, computed {actual:03}"),
            body_end,
        ));
    }
    Ok(())
}

fn parse_ascii<T: std::str::FromStr>(bytes: &[u8]) -> Option<T> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn tag_number(tag: &str) -> Option<u32> {
    tag.parse().ok()
}

/// Cursor over a FIX tag=value byte string.
pub struct Deserializer<'de> {
    input: &'de [u8],
    pos: usize,
    /// Tags of the records currently open, outermost first.
    open: Vec<&'static [&'static str]>,
    /// `ApplVerID` to assume on FIXT.1.1 when a message has no ApplVerID(1128).
    default_appl_ver_id: Option<String>,
}

impl<'de> Deserializer<'de> {
    /// A deserializer reading `input` from the start.
    #[must_use]
    pub fn new(input: &'de [u8]) -> Self {
        Deserializer { input, pos: 0, open: Vec::new(), default_appl_ver_id: None }
    }

    /// The `ApplVerID` agreed at Logon as DefaultApplVerID(1137): used to pick the
    /// application version of FIXT.1.1 messages without ApplVerID(1128).
    #[must_use]
    pub fn default_appl_ver_id(mut self, appl_ver_id: impl Into<String>) -> Self {
        self.default_appl_ver_id = Some(appl_ver_id.into());
        self
    }

    /// Fails unless the whole input was consumed.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Malformed`] when input is left.
    pub fn end(&self) -> Result<()> {
        if self.pos < self.input.len() {
            Err(Error::at(ErrorKind::Malformed, "trailing data after message", self.pos))
        } else {
            Ok(())
        }
    }

    /// Looks at the next tag without consuming it.
    /// Returns the tag and the offset where its value starts.
    fn peek_tag(&self) -> Result<Option<(&'de str, usize)>> {
        let rest = &self.input[self.pos..];
        if rest.is_empty() {
            return Ok(None);
        }
        let eq = rest
            .iter()
            .position(|&b| b == b'=' || b == SOH)
            .filter(|&i| rest[i] == b'=')
            .ok_or_else(|| Error::at(ErrorKind::Malformed, "field without '='", self.pos))?;
        let tag = &rest[..eq];
        if tag.is_empty() || tag.len() > 9 || tag[0] == b'0' || !tag.iter().all(u8::is_ascii_digit) {
            return Err(Error::at(
                ErrorKind::Malformed,
                format!("invalid tag {:?}", String::from_utf8_lossy(tag)),
                self.pos,
            ));
        }
        // All bytes are ASCII digits.
        let tag = std::str::from_utf8(tag).expect("ASCII digits");
        Ok(Some((tag, self.pos + eq + 1)))
    }

    /// Reads a value up to the next SOH and moves past it.
    fn read_value(&mut self) -> Result<&'de [u8]> {
        let rest = &self.input[self.pos..];
        let end = rest
            .iter()
            .position(|&b| b == SOH)
            .ok_or_else(|| Error::at(ErrorKind::Malformed, "field not terminated by SOH", self.pos))?;
        self.pos += end + 1;
        Ok(&rest[..end])
    }

    /// Finds the value of `tag` among the fields ahead, without consuming anything.
    ///
    /// Steps over the standard length-prefixed fields, whose data may contain
    /// SOH. Anything it cannot tokenize ends the scan with `None`: the real
    /// decoding reports the error, with the type's knowledge of the fields.
    fn scan_for(&self, tag: &str) -> Option<&'de str> {
        let mut probe = Deserializer::new(self.input);
        probe.pos = self.pos;
        while let Ok(Some((t, start))) = probe.peek_tag() {
            probe.pos = start;
            let value = probe.read_value().ok()?;
            if t == tag {
                return std::str::from_utf8(value).ok();
            }
            if crate::STANDARD_LENGTH_TAGS.binary_search(&tag_number(t)?).is_ok() {
                let len: usize = parse_ascii(value)?;
                let (_, data_start) = probe.peek_tag().ok()??;
                let end = data_start.checked_add(len)?;
                if probe.input.get(end) != Some(&SOH) {
                    return None;
                }
                probe.pos = end + 1;
            }
        }
        None
    }

    fn record<V: Visitor<'de>>(
        &mut self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        let kind = if self.open.is_empty() { Kind::Message } else { Kind::GroupEntry };
        self.open.push(fields);
        let result = visitor.visit_map(RecordAccess { de: &mut *self, name, fields, kind, seen: Vec::new(), tag: "" });
        self.open.pop();
        result.map_err(|e| e.in_record(name, self.pos))
    }

    /// Whether a record enclosing the current one declares `tag`.
    fn enclosing_declares(&self, tag: &str) -> bool {
        FRAMING_TAGS.contains(&tag)
            || self.open[..self.open.len().saturating_sub(1)].iter().any(|fields| fields.contains(&tag))
    }
}

/// Record level: messages and group entries.
impl<'de> de::Deserializer<'de> for &mut Deserializer<'de> {
    type Error = Error;

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        self.record(name, fields, visitor)
    }

    /// Every remaining field, e.g. into a `BTreeMap<String, String>` to inspect a message.
    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_map(RecordAccess {
            de: &mut *self,
            name: "map",
            fields: &[],
            kind: Kind::Map,
            seen: Vec::new(),
            tag: "",
        })
    }

    /// Message dispatch. Generated message enums are named after their
    /// `BeginString` and have one variant per `MsgType`; two special names select
    /// the variant by `BeginString` or by `ApplVerID` instead.
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        let begin_string = match self.peek_tag()? {
            Some(("8", _)) => self.scan_for("8"),
            _ => None,
        };
        let variant = match name {
            BEGIN_STRING_DISPATCH => {
                // Content is decoded from the same position by the version's own enum.
                let begin_string = begin_string
                    .ok_or_else(|| Error::at(ErrorKind::BeginString, "missing BeginString(8)", self.pos))?;
                return visitor.visit_enum(MessageAccess { de: self, variant: begin_string.to_owned() });
            }
            APPL_VER_ID_DISPATCH => {
                let msg_type = self
                    .scan_for("35")
                    .ok_or_else(|| Error::at(ErrorKind::UnknownMsgType, "missing MsgType(35)", self.pos))?;
                let appl_ver_id = match self.scan_for("1128") {
                    Some(v) => v.to_owned(),
                    None => self.default_appl_ver_id.clone().unwrap_or_default(),
                };
                format!("{msg_type}\x01{appl_ver_id}")
            }
            _ => {
                if let Some(begin_string) = begin_string {
                    if begin_string != name {
                        return Err(Error::at(
                            ErrorKind::BeginString,
                            format!("BeginString(8) is {begin_string:?}, expected {name:?}"),
                            self.pos,
                        ));
                    }
                }
                self.scan_for("35")
                    .ok_or_else(|| Error::at(ErrorKind::UnknownMsgType, "missing MsgType(35)", self.pos))?
                    .to_owned()
            }
        };
        visitor.visit_enum(MessageAccess { de: self, variant })
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_map(visitor)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct seq tuple tuple_struct identifier ignored_any
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Reads to the end of input, skipping framing tags.
    Message,
    /// Ends at a tag it has already read, or that an enclosing record declares.
    /// Tags no record declares stay in the entry, whose type rejects or skips them.
    GroupEntry,
    /// Every field, as is.
    Map,
}

/// Yields the fields of one record as (tag, value) pairs.
struct RecordAccess<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    name: &'static str,
    /// Tags the record accepts; for a group entry the first is the delimiter.
    fields: &'static [&'static str],
    kind: Kind,
    /// Tags already read, for group entries.
    seen: Vec<&'de str>,
    /// Tag of the value about to be read.
    tag: &'de str,
}

impl RecordAccess<'_, '_> {
    fn delimiter(&self) -> &'static str {
        self.fields.first().copied().unwrap_or("?")
    }
}

impl<'de> de::MapAccess<'de> for RecordAccess<'_, 'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>> {
        let mut next = self.de.peek_tag()?;
        match self.kind {
            Kind::Message => {
                while let Some((_, value_start)) = next.filter(|(tag, _)| FRAMING_TAGS.contains(tag)) {
                    self.de.pos = value_start;
                    self.de.read_value()?;
                    next = self.de.peek_tag()?;
                }
            }
            Kind::GroupEntry => match next {
                None if self.seen.is_empty() => {
                    return Err(Error::at(
                        ErrorKind::GroupCount,
                        format!("expected an entry starting with tag {}, reached end of message", self.delimiter()),
                        self.de.pos,
                    ));
                }
                None => return Ok(None),
                Some((tag, _)) if self.seen.is_empty() => {
                    if tag != self.delimiter() {
                        let (kind, msg) = if self.fields.contains(&tag) {
                            (
                                ErrorKind::GroupDelimiter,
                                format!("entry must start with tag {}, found tag {tag}", self.delimiter()),
                            )
                        } else {
                            (
                                ErrorKind::GroupCount,
                                format!(
                                    "fewer entries than NumInGroup: expected tag {}, found tag {tag}",
                                    self.delimiter()
                                ),
                            )
                        };
                        return Err(Error::at(kind, msg, self.de.pos).with_context(self.name));
                    }
                    self.seen.push(tag);
                }
                Some((tag, _)) => {
                    let declared = self.fields.contains(&tag);
                    if self.seen.contains(&tag) || (!declared && self.de.enclosing_declares(tag)) {
                        return Ok(None);
                    }
                    self.seen.push(tag);
                }
            },
            Kind::Map => {}
        }
        let Some((tag, value_start)) = next else { return Ok(None) };
        self.tag = tag;
        self.de.pos = value_start;
        seed.deserialize(BorrowedStrDeserializer::new(tag)).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value> {
        seed.deserialize(ValueDe { de: &mut *self.de, tag: self.tag })
    }
}

/// Message enum: variant chosen by the format, content is the whole message.
struct MessageAccess<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    variant: String,
}

impl<'de> de::EnumAccess<'de> for MessageAccess<'_, 'de> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self)> {
        let variant = seed.deserialize(self.variant.as_str().into_deserializer()).map_err(|e: Error| {
            if e.kind() == ErrorKind::ValueOutOfRange {
                Error::new(
                    ErrorKind::UnknownMsgType,
                    format!("MsgType(35) {:?} is not a message of this dictionary", self.variant),
                )
                .with_tag(35)
            } else {
                e
            }
        })?;
        Ok((variant, self))
    }
}

impl<'de> de::VariantAccess<'de> for MessageAccess<'_, 'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<()> {
        Err(Error::new(ErrorKind::Other, "message variants must hold a struct"))
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value> {
        seed.deserialize(&mut *self.de)
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, _visitor: V) -> Result<V::Value> {
        Err(Error::new(ErrorKind::Other, "message variants must hold a struct"))
    }

    fn struct_variant<V: Visitor<'de>>(self, _fields: &'static [&'static str], _visitor: V) -> Result<V::Value> {
        Err(Error::new(ErrorKind::Other, "message variants must hold a struct"))
    }
}

/// Field level: the value of `tag`.
struct ValueDe<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    tag: &'de str,
}

impl<'de> ValueDe<'_, 'de> {
    fn tag_number(&self) -> u32 {
        tag_number(self.tag).unwrap_or(0)
    }

    fn bytes(&mut self) -> Result<(&'de [u8], usize)> {
        let start = self.de.pos;
        let value = self.de.read_value()?;
        if value.is_empty() {
            return Err(
                Error::at(ErrorKind::EmptyValue, "tag specified without a value", start).with_tag(self.tag_number())
            );
        }
        Ok((value, start))
    }

    fn str(&mut self) -> Result<(&'de str, usize)> {
        let (bytes, start) = self.bytes()?;
        let s = std::str::from_utf8(bytes)
            .map_err(|_| Error::at(ErrorKind::Malformed, "value is not UTF-8", start).with_tag(self.tag_number()))?;
        Ok((s, start))
    }

    /// Adds the tag and offset to errors raised while reading this value.
    fn ctx(tag: u32, start: usize) -> impl FnOnce(Error) -> Error {
        move |e| e.with_tag(tag).with_offset(start)
    }

    fn parse<T: std::str::FromStr>(&mut self, what: &str) -> Result<(T, usize)> {
        let (s, start) = self.str()?;
        let v = s.parse().map_err(|_| {
            Error::at(ErrorKind::InvalidFormat, format!("{s:?} is not a valid {what}"), start)
                .with_tag(self.tag_number())
        })?;
        Ok((v, start))
    }

    fn unsupported(&self, what: &str) -> Error {
        Error::at(ErrorKind::Other, format!("a field value cannot be a {what}"), self.de.pos)
            .with_tag(self.tag_number())
    }
}

macro_rules! parse_number {
    ($($method:ident => $visit:ident: $ty:ty,)*) => {$(
        fn $method<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value> {
            let (v, start) = self.parse::<$ty>(stringify!($ty))?;
            visitor.$visit(v).map_err(Self::ctx(self.tag_number(), start))
        }
    )*};
}

impl<'de> de::Deserializer<'de> for ValueDe<'_, 'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value> {
        let (s, start) = self.str()?;
        visitor.visit_borrowed_str(s).map_err(Self::ctx(self.tag_number(), start))
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_any(visitor)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_any(visitor)
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_any(visitor)
    }

    fn deserialize_bytes<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value> {
        let (b, start) = self.bytes()?;
        visitor.visit_borrowed_bytes(b).map_err(Self::ctx(self.tag_number(), start))
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_bool<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value> {
        let (s, start) = self.str()?;
        let v = match s {
            "Y" => true,
            "N" => false,
            _ => {
                return Err(Error::at(ErrorKind::ValueOutOfRange, format!("{s:?} is not a Boolean (Y/N)"), start)
                    .with_tag(self.tag_number()));
            }
        };
        visitor.visit_bool(v).map_err(Self::ctx(self.tag_number(), start))
    }

    fn deserialize_char<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value> {
        let (s, start) = self.str()?;
        let mut chars = s.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => visitor.visit_char(c).map_err(Self::ctx(self.tag_number(), start)),
            _ => Err(Error::at(ErrorKind::InvalidFormat, format!("{s:?} is not a single char"), start)
                .with_tag(self.tag_number())),
        }
    }

    parse_number! {
        deserialize_i8 => visit_i8: i8,
        deserialize_i16 => visit_i16: i16,
        deserialize_i32 => visit_i32: i32,
        deserialize_i64 => visit_i64: i64,
        deserialize_i128 => visit_i128: i128,
        deserialize_u8 => visit_u8: u8,
        deserialize_u16 => visit_u16: u16,
        deserialize_u32 => visit_u32: u32,
        deserialize_u64 => visit_u64: u64,
        deserialize_u128 => visit_u128: u128,
        deserialize_f32 => visit_f32: f32,
        deserialize_f64 => visit_f64: f64,
    }

    /// A field is only yielded when present, so an `Option` field here is always `Some`.
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _name: &'static str, visitor: V) -> Result<V::Value> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        mut self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value> {
        let (s, start) = self.str()?;
        BorrowedStrDeserializer::<Error>::new(s)
            .deserialize_enum(name, variants, visitor)
            .map_err(Self::ctx(self.tag_number(), start))
    }

    /// A repeating group: the value is the `NumInGroup` count, the entries follow.
    fn deserialize_seq<V: Visitor<'de>>(mut self, visitor: V) -> Result<V::Value> {
        let (count, start) = self.parse::<usize>("NumInGroup")?;
        let tag = self.tag_number();
        let mut access = GroupAccess { de: &mut *self.de, remaining: count };
        let value = visitor.visit_seq(&mut access)?;
        if access.remaining != 0 {
            return Err(Error::at(ErrorKind::GroupCount, format!("{} entries left unread", access.remaining), start)
                .with_tag(tag));
        }
        Ok(value)
    }

    /// [`crate::RawData`]: the value is a length, the next field holds exactly that many bytes.
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        mut self,
        name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value> {
        if name != RAW_DATA || len != 2 {
            return Err(self.unsupported("tuple struct"));
        }
        let (data_len, start) = self.parse::<usize>("Length")?;
        let length_tag = self.tag_number();
        let (data_tag, data_start) = self.de.peek_tag()?.ok_or_else(|| {
            Error::at(ErrorKind::MissingTag, "data field missing after its length", self.de.pos).with_tag(length_tag)
        })?;
        let data_tag: u32 = tag_number(data_tag).unwrap_or(0);
        let data_end =
            data_start.checked_add(data_len).filter(|&end| self.de.input.get(end) == Some(&SOH)).ok_or_else(|| {
                Error::at(
                    ErrorKind::InvalidFormat,
                    format!("expected {data_len} bytes of data (from tag {length_tag}) followed by SOH"),
                    data_start,
                )
                .with_tag(data_tag)
            })?;
        let data = &self.de.input[data_start..data_end];
        self.de.pos = data_end + 1;
        visitor.visit_seq(RawDataAccess { tag: Some(data_tag), data: Some(data) }).map_err(Self::ctx(length_tag, start))
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value> {
        self.de.read_value()?;
        visitor.visit_unit()
    }

    fn deserialize_unit<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value> {
        Err(self.unsupported("unit"))
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(self, _name: &'static str, _visitor: V) -> Result<V::Value> {
        Err(self.unsupported("unit struct"))
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _len: usize, _visitor: V) -> Result<V::Value> {
        Err(self.unsupported("tuple"))
    }

    fn deserialize_map<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value> {
        Err(self.unsupported("map"))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value> {
        Err(self.unsupported("struct (use a repeating group)"))
    }
}

/// Entries of a repeating group.
struct GroupAccess<'a, 'de> {
    de: &'a mut Deserializer<'de>,
    remaining: usize,
}

impl<'de> de::SeqAccess<'de> for &mut GroupAccess<'_, 'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        seed.deserialize(&mut *self.de).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        // NumInGroup comes from the input: do not let it drive a huge allocation.
        Some(self.remaining.min(64))
    }
}

/// (data tag, data bytes) for [`crate::RawData`].
struct RawDataAccess<'de> {
    tag: Option<u32>,
    data: Option<&'de [u8]>,
}

impl<'de> de::SeqAccess<'de> for RawDataAccess<'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>> {
        if let Some(tag) = self.tag.take() {
            let de: U32Deserializer<Error> = tag.into_deserializer();
            return seed.deserialize(de).map(Some);
        }
        if let Some(data) = self.data.take() {
            return seed.deserialize(BorrowedBytesDeserializer::new(data)).map(Some);
        }
        Ok(None)
    }
}
