use std::fmt;

/// What went wrong, in terms a FIX session can act on.
///
/// [`Error::session_reject_reason`] maps it to SessionRejectReason(373).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// Not tag=value: missing `=`, non-numeric tag, missing SOH, invalid UTF-8.
    Malformed,
    /// A field without a value (`tag=` followed by SOH).
    EmptyValue,
    /// BeginString(8) is missing or not the one the type expects.
    BeginString,
    /// BodyLength(9) is missing or does not match the message.
    BodyLength,
    /// CheckSum(10) is missing or does not match the message.
    CheckSum,
    /// MsgType(35) is missing or not a message of the dictionary.
    UnknownMsgType,
    /// A tag the message (or group entry) does not declare.
    UnknownTag,
    /// A required tag is absent.
    MissingTag,
    /// A tag appears twice in the same message or group entry.
    DuplicateTag,
    /// A value outside the enumerated values of its field.
    ValueOutOfRange,
    /// A value that does not parse as its field's type.
    InvalidFormat,
    /// A repeating group whose `NumInGroup` does not match its entries.
    GroupCount,
    /// A group entry that does not start with the group's delimiter tag.
    GroupDelimiter,
    /// A value that cannot be encoded, e.g. a string containing SOH.
    Encode,
    /// Anything else, e.g. an error raised by a custom `Deserialize` impl.
    Other,
}

/// Error raised while encoding or decoding a FIX message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    msg: String,
    tag: Option<u32>,
    offset: Option<usize>,
}

impl Error {
    pub(crate) fn new(kind: ErrorKind, msg: impl Into<String>) -> Self {
        Error { kind, msg: msg.into(), tag: None, offset: None }
    }

    pub(crate) fn at(kind: ErrorKind, msg: impl Into<String>, offset: usize) -> Self {
        Error { kind, msg: msg.into(), tag: None, offset: Some(offset) }
    }

    pub(crate) fn with_tag(mut self, tag: u32) -> Self {
        self.tag.get_or_insert(tag);
        self
    }

    pub(crate) fn with_offset(mut self, offset: usize) -> Self {
        self.offset.get_or_insert(offset);
        self
    }

    /// Names the record in errors raised by a generated visitor, which does not know it.
    pub(crate) fn in_record(mut self, name: &str, pos: usize) -> Self {
        match (self.kind, self.msg.as_str()) {
            (ErrorKind::UnknownTag, "not a field of this message") => self.msg = format!("not a field of {name}"),
            (ErrorKind::MissingTag, "required tag missing") => self.msg = format!("required tag missing in {name}"),
            _ => {}
        }
        self.with_offset(pos)
    }

    pub(crate) fn with_context(mut self, context: &str) -> Self {
        self.msg = format!("{}: {}", context, self.msg);
        self
    }

    /// What went wrong.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The tag the error is about, when there is one.
    #[must_use]
    pub fn tag(&self) -> Option<u32> {
        self.tag
    }

    /// Byte offset in the input where decoding failed, when known.
    #[must_use]
    pub fn offset(&self) -> Option<usize> {
        self.offset
    }

    /// The description, without tag or offset.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.msg
    }

    /// SessionRejectReason(373) to put in a session-level Reject(3), if the
    /// error is one the FIX session layer defines a reason for.
    #[must_use]
    pub fn session_reject_reason(&self) -> Option<u32> {
        Some(match self.kind {
            ErrorKind::MissingTag => 1,
            ErrorKind::UnknownTag => 2,
            ErrorKind::EmptyValue => 4,
            ErrorKind::ValueOutOfRange => 5,
            ErrorKind::InvalidFormat => 6,
            ErrorKind::UnknownMsgType => 11,
            ErrorKind::DuplicateTag => 13,
            ErrorKind::GroupDelimiter => 15,
            ErrorKind::GroupCount => 16,
            _ => return None,
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(tag) = self.tag {
            write!(f, "tag {tag}: ")?;
        }
        f.write_str(&self.msg)?;
        if let Some(offset) = self.offset {
            write!(f, " (at byte {offset})")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

fn parse_tag(field: &str) -> Option<u32> {
    field.parse().ok()
}

impl serde::de::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Error::new(ErrorKind::Other, msg.to_string())
    }

    fn invalid_type(unexp: serde::de::Unexpected<'_>, exp: &dyn serde::de::Expected) -> Self {
        Error::new(ErrorKind::InvalidFormat, format!("invalid value {unexp}, expected {exp}"))
    }

    fn invalid_value(unexp: serde::de::Unexpected<'_>, exp: &dyn serde::de::Expected) -> Self {
        Error::new(ErrorKind::InvalidFormat, format!("invalid value {unexp}, expected {exp}"))
    }

    fn invalid_length(len: usize, exp: &dyn serde::de::Expected) -> Self {
        Error::new(ErrorKind::GroupCount, format!("{len} entries, expected {exp}"))
    }

    fn unknown_variant(variant: &str, _expected: &'static [&'static str]) -> Self {
        Error::new(ErrorKind::ValueOutOfRange, format!("{variant:?} is not one of the field's values"))
    }

    fn unknown_field(field: &str, _expected: &'static [&'static str]) -> Self {
        let e = Error::new(ErrorKind::UnknownTag, "not a field of this message");
        match parse_tag(field) {
            Some(tag) => e.with_tag(tag),
            None => Error::new(ErrorKind::UnknownTag, format!("unknown field {field:?}")),
        }
    }

    fn missing_field(field: &'static str) -> Self {
        let e = Error::new(ErrorKind::MissingTag, "required tag missing");
        match parse_tag(field) {
            Some(tag) => e.with_tag(tag),
            None => Error::new(ErrorKind::MissingTag, format!("missing field {field:?}")),
        }
    }

    fn duplicate_field(field: &'static str) -> Self {
        let e = Error::new(ErrorKind::DuplicateTag, "tag appears more than once");
        match parse_tag(field) {
            Some(tag) => e.with_tag(tag),
            None => Error::new(ErrorKind::DuplicateTag, format!("duplicate field {field:?}")),
        }
    }
}

impl serde::ser::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Error::new(ErrorKind::Encode, msg.to_string())
    }
}

/// Result of encoding or decoding.
pub type Result<T> = std::result::Result<T, Error>;
