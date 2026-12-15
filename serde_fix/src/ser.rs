//! Serialization.
//!
//! * [`Serializer`] writes *records*: a message enum (newtype variant: framing
//!   with 8, 9, 35 and 10), a message struct, or a group entry (struct).
//! * [`ValueSer`] writes one field: `tag=value<SOH>`, or for a group
//!   `tag=count<SOH>` followed by the entries, or for raw data
//!   `lentag=len<SOH>datatag=bytes<SOH>`.

use std::io::Write as _;

use serde::ser::{self, Impossible, Serialize};

use crate::error::{Error, ErrorKind, Result};
use crate::{APPL_VER_ID_DISPATCH, BEGIN_STRING_DISPATCH, RAW_DATA, SOH};

/// Encodes a value.
///
/// For a message enum this produces a complete message: BeginString(8) from the
/// enum's serde name, BodyLength(9), MsgType(35) from the variant, the fields,
/// and CheckSum(10). For a struct it produces only its fields.
///
/// # Errors
///
/// [`ErrorKind::Encode`] when the value cannot be written as FIX, e.g. a group
/// entry without its delimiter field, or a value containing SOH.
pub fn to_bytes<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    value.serialize(Serializer { out: &mut out })?;
    Ok(out)
}

/// Encodes a single value as it would appear after `tag=`, e.g. `Side::Buy` as `1`.
///
/// # Errors
///
/// [`ErrorKind::Encode`] when `value` is not a single FIX value.
pub fn value_to_string<T: Serialize + ?Sized>(value: &T) -> Result<String> {
    let mut out = Vec::new();
    value.serialize(ValueSer { out: &mut out, key: None })?;
    String::from_utf8(out).map_err(|_| Error::new(ErrorKind::Encode, "value is not UTF-8"))
}

/// Record serializer.
pub struct Serializer<'a> {
    out: &'a mut Vec<u8>,
}

fn unsupported_record(what: &str) -> Error {
    Error::new(
        ErrorKind::Encode,
        format!("a {what} cannot be serialized as a FIX message; use a struct or a message enum"),
    )
}

macro_rules! reject {
    ($err:expr; $($method:ident($($arg:ident: $ty:ty),*),)*) => {$(
        fn $method(self, $($arg: $ty),*) -> Result<Self::Ok> {
            $(let _ = $arg;)*
            Err($err(stringify!($method)))
        }
    )*};
}

impl<'a> ser::Serializer for Serializer<'a> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Impossible<(), Error>;
    type SerializeTuple = Impossible<(), Error>;
    type SerializeTupleStruct = Impossible<(), Error>;
    type SerializeTupleVariant = Impossible<(), Error>;
    type SerializeMap = Impossible<(), Error>;
    type SerializeStruct = RecordSer<'a>;
    type SerializeStructVariant = Impossible<(), Error>;

    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<RecordSer<'a>> {
        Ok(RecordSer { out: self.out })
    }

    /// A message: `name` is the `BeginString`, `variant` the `MsgType`.
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<()> {
        // Enums that only choose a version: the version's own enum does the framing.
        if name == BEGIN_STRING_DISPATCH || name == APPL_VER_ID_DISPATCH {
            return value.serialize(self);
        }
        let mut body = Vec::with_capacity(256);
        write_field(&mut body, "35", variant.as_bytes())?;
        value.serialize(Serializer { out: &mut body })?;

        let start = self.out.len();
        write_field(self.out, "8", name.as_bytes())?;
        write_field(self.out, "9", body.len().to_string().as_bytes())?;
        self.out.extend_from_slice(&body);
        let sum = crate::checksum(&self.out[start..]);
        write_field(self.out, "10", format!("{sum:03}").as_bytes())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _name: &'static str, value: &T) -> Result<()> {
        value.serialize(self)
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<()> {
        value.serialize(self)
    }

    reject! { unsupported_record;
        serialize_bool(v: bool), serialize_i8(v: i8), serialize_i16(v: i16), serialize_i32(v: i32),
        serialize_i64(v: i64), serialize_u8(v: u8), serialize_u16(v: u16), serialize_u32(v: u32),
        serialize_u64(v: u64), serialize_f32(v: f32), serialize_f64(v: f64), serialize_char(v: char),
        serialize_str(v: &str), serialize_bytes(v: &[u8]), serialize_none(), serialize_unit(),
        serialize_unit_struct(n: &'static str),
        serialize_unit_variant(n: &'static str, i: u32, v: &'static str),
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq> {
        Err(unsupported_record("sequence"))
    }
    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple> {
        Err(unsupported_record("tuple"))
    }
    fn serialize_tuple_struct(self, _n: &'static str, _len: usize) -> Result<Self::SerializeTupleStruct> {
        Err(unsupported_record("tuple struct"))
    }
    fn serialize_tuple_variant(
        self,
        _n: &'static str,
        _i: u32,
        _v: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant> {
        Err(unsupported_record("tuple variant"))
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap> {
        Err(unsupported_record("map"))
    }
    fn serialize_struct_variant(
        self,
        _n: &'static str,
        _i: u32,
        _v: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant> {
        Err(unsupported_record("struct variant"))
    }
}

fn write_field(out: &mut Vec<u8>, tag: &str, value: &[u8]) -> Result<()> {
    if value.contains(&SOH) {
        return Err(Error::new(
            ErrorKind::Encode,
            format!("tag {tag}: value contains SOH; use RawData for binary data"),
        ));
    }
    out.extend_from_slice(tag.as_bytes());
    out.push(b'=');
    out.extend_from_slice(value);
    out.push(SOH);
    Ok(())
}

/// Fields of a message or group entry, in declaration order.
pub struct RecordSer<'a> {
    out: &'a mut Vec<u8>,
}

impl ser::SerializeStruct for RecordSer<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<()> {
        value.serialize(ValueSer { out: &mut *self.out, key: Some(key) })
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

/// One field. With `key: None` it writes the bare value (see [`value_to_string`]).
struct ValueSer<'a> {
    out: &'a mut Vec<u8>,
    key: Option<&'static str>,
}

impl ValueSer<'_> {
    fn write(self, value: &[u8]) -> Result<()> {
        if let Some(tag) = self.key {
            write_field(self.out, tag, value)
        } else {
            self.out.extend_from_slice(value);
            Ok(())
        }
    }

    fn write_display(self, value: impl std::fmt::Display) -> Result<()> {
        let mut buf = Vec::with_capacity(24);
        write!(buf, "{value}").expect("writing to a Vec cannot fail");
        self.write(&buf)
    }

    fn unsupported(&self, what: &str) -> Error {
        Error::new(ErrorKind::Encode, format!("tag {}: a field value cannot be a {what}", self.key.unwrap_or("?")))
    }
}

macro_rules! display_numbers {
    ($($method:ident: $ty:ty,)*) => {$(
        fn $method(self, v: $ty) -> Result<()> {
            self.write_display(v)
        }
    )*};
}

impl<'a> ser::Serializer for ValueSer<'a> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = GroupSer<'a>;
    type SerializeTuple = Impossible<(), Error>;
    type SerializeTupleStruct = RawDataSer<'a>;
    type SerializeTupleVariant = Impossible<(), Error>;
    type SerializeMap = Impossible<(), Error>;
    type SerializeStruct = Impossible<(), Error>;
    type SerializeStructVariant = Impossible<(), Error>;

    fn serialize_bool(self, v: bool) -> Result<()> {
        self.write(if v { b"Y" } else { b"N" })
    }

    display_numbers! {
        serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64, serialize_i128: i128,
        serialize_u8: u8, serialize_u16: u16, serialize_u32: u32, serialize_u64: u64, serialize_u128: u128,
    }

    fn serialize_f32(self, v: f32) -> Result<()> {
        self.serialize_f64(f64::from(v))
    }

    fn serialize_f64(self, v: f64) -> Result<()> {
        if !v.is_finite() {
            return Err(Error::new(
                ErrorKind::Encode,
                format!("tag {}: {v} cannot be encoded", self.key.unwrap_or("?")),
            ));
        }
        self.write_display(v)
    }

    fn serialize_char(self, v: char) -> Result<()> {
        let mut buf = [0u8; 4];
        self.write(v.encode_utf8(&mut buf).as_bytes())
    }

    fn serialize_str(self, v: &str) -> Result<()> {
        self.write(v.as_bytes())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<()> {
        self.write(v)
    }

    fn serialize_none(self) -> Result<()> {
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<()> {
        value.serialize(self)
    }

    fn serialize_unit_variant(self, _name: &'static str, _index: u32, variant: &'static str) -> Result<()> {
        self.write(variant.as_bytes())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _name: &'static str, value: &T) -> Result<()> {
        value.serialize(self)
    }

    /// A repeating group: `tag=count`, then each entry as a record.
    fn serialize_seq(self, len: Option<usize>) -> Result<GroupSer<'a>> {
        let len = len.ok_or_else(|| self.unsupported("sequence of unknown length"))?;
        if self.key.is_none() {
            return Err(self.unsupported("repeating group outside a record"));
        }
        let out = self.out;
        write_field(out, self.key.unwrap(), len.to_string().as_bytes())?;
        Ok(GroupSer { out })
    }

    fn serialize_tuple_struct(self, name: &'static str, len: usize) -> Result<RawDataSer<'a>> {
        match (name, self.key) {
            (RAW_DATA, Some(key)) if len == 2 => {
                Ok(RawDataSer { out: self.out, length_tag: key, data_tag: None, data: None })
            }
            _ => Err(self.unsupported("tuple struct")),
        }
    }

    fn serialize_unit(self) -> Result<()> {
        Err(self.unsupported("unit"))
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<()> {
        Err(self.unsupported("unit struct"))
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _n: &'static str,
        _i: u32,
        _v: &'static str,
        _value: &T,
    ) -> Result<()> {
        Err(self.unsupported("newtype variant"))
    }
    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple> {
        Err(self.unsupported("tuple"))
    }
    fn serialize_tuple_variant(
        self,
        _n: &'static str,
        _i: u32,
        _v: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant> {
        Err(self.unsupported("tuple variant"))
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap> {
        Err(self.unsupported("map"))
    }
    fn serialize_struct(self, _n: &'static str, _len: usize) -> Result<Self::SerializeStruct> {
        Err(self.unsupported("struct (use a repeating group)"))
    }
    fn serialize_struct_variant(
        self,
        _n: &'static str,
        _i: u32,
        _v: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant> {
        Err(self.unsupported("struct variant"))
    }
}

/// Entries of a repeating group.
pub struct GroupSer<'a> {
    out: &'a mut Vec<u8>,
}

impl ser::SerializeSeq for GroupSer<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        value.serialize(Serializer { out: &mut *self.out })
    }

    fn end(self) -> Result<()> {
        Ok(())
    }
}

/// Collects (data tag, bytes) and writes the length field followed by the data field.
pub struct RawDataSer<'a> {
    out: &'a mut Vec<u8>,
    length_tag: &'static str,
    data_tag: Option<String>,
    data: Option<Vec<u8>>,
}

impl ser::SerializeTupleStruct for RawDataSer<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<()> {
        let mut buf = Vec::new();
        value.serialize(ValueSer { out: &mut buf, key: None })?;
        if self.data_tag.is_none() {
            self.data_tag =
                Some(String::from_utf8(buf).map_err(|_| Error::new(ErrorKind::Encode, "invalid data tag"))?);
        } else {
            self.data = Some(buf);
        }
        Ok(())
    }

    fn end(self) -> Result<()> {
        let (Some(tag), Some(data)) = (self.data_tag, self.data) else {
            return Err(Error::new(ErrorKind::Encode, format!("tag {}: incomplete raw data", self.length_tag)));
        };
        write_field(self.out, self.length_tag, data.len().to_string().as_bytes())?;
        // The data itself may contain SOH: that is the point of the length prefix.
        self.out.extend_from_slice(tag.as_bytes());
        self.out.push(b'=');
        self.out.extend_from_slice(&data);
        self.out.push(SOH);
        Ok(())
    }
}
