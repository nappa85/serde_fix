//! FIX dates and times.
//!
//! Each type keeps the precision it was read with (how many fractional digits,
//! whether seconds were present), so re-encoding reproduces the input. Equality,
//! ordering and hashing compare the instant only.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::Offset;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};

use super::{ParseValueError, string_serde};

/// Minimal cursor over ASCII input.
struct Cursor<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Cursor<'a> {
    fn new(s: &'a str) -> Self {
        Cursor { s: s.as_bytes(), i: 0 }
    }

    /// `n` (at most 9) ASCII digits.
    fn digits(&mut self, n: usize) -> Option<i32> {
        let part = self.s.get(self.i..self.i + n)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.i += n;
        Some(part.iter().fold(0, |acc, d| acc * 10 + i32::from(d - b'0')))
    }

    fn two(&mut self) -> Option<i8> {
        self.digits(2).and_then(|v| i8::try_from(v).ok())
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn done(&self) -> bool {
        self.i == self.s.len()
    }

    /// `.d{1,9}` if present: (nanoseconds, digits).
    fn fraction(&mut self) -> Result<(i32, u8), &'static str> {
        if !self.eat(b'.') {
            return Ok((0, 0));
        }
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        let part = &self.s[start..self.i];
        match u8::try_from(part.len()) {
            Ok(0) => Err("no digits after '.'"),
            Ok(digits @ 1..=9) => {
                let value = part.iter().fold(0i32, |acc, d| acc * 10 + i32::from(d - b'0'));
                Ok((value * 10i32.pow(9 - u32::from(digits)), digits))
            }
            _ => Err("precision finer than nanoseconds is not supported"),
        }
    }

    fn date(&mut self) -> Result<Date, &'static str> {
        let y = self.digits(4).and_then(|v| i16::try_from(v).ok());
        let (m, d) = (self.two(), self.two());
        let (Some(y), Some(m), Some(d)) = (y, m, d) else { return Err("expected YYYYMMDD") };
        Date::new(y, m, d).map_err(|_| "no such date")
    }

    /// `HH:MM[:SS[.f]]`, seconds required unless `seconds_optional`.
    /// Returns the time and how it was written.
    fn time(&mut self, seconds_optional: bool) -> Result<(Time, Precision), &'static str> {
        let h = self.two().ok_or("expected HH")?;
        if !self.eat(b':') {
            return Err("expected ':' after HH");
        }
        let m = self.two().ok_or("expected MM")?;
        let (s, nanos, digits, has_seconds) = if self.eat(b':') {
            let s = self.two().ok_or("expected SS")?;
            let (nanos, digits) = self.fraction()?;
            (s, nanos, digits, true)
        } else if seconds_optional {
            (0, 0, 0, false)
        } else {
            return Err("expected ':SS'");
        };
        // FIX allows second 60 for leap seconds. jiff has no leap seconds: keep
        // second 59 and remember that it was written as 60.
        let leap = s == 60;
        let s = if leap { 59 } else { s };
        let time = Time::new(h, m, s, nanos).map_err(|_| "no such time")?;
        Ok((time, Precision { has_seconds, digits, leap }))
    }
}

/// How a time was written: with or without seconds, how many fractional
/// digits, and whether the second was a leap second (60).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Precision {
    has_seconds: bool,
    digits: u8,
    leap: bool,
}

impl Precision {
    /// The shortest of seconds, milliseconds, microseconds or nanoseconds that represents `nanos` exactly.
    fn minimal(nanos: i32) -> Self {
        let digits = match nanos {
            0 => 0,
            n if n % 1_000_000 == 0 => 3,
            n if n % 1_000 == 0 => 6,
            _ => 9,
        };
        Precision { has_seconds: true, digits, leap: false }
    }

    /// `digits` fractional digits (at most 9), or more if `nanos` needs them.
    fn at_least(digits: u8, nanos: i32) -> Self {
        let digits = digits.min(9);
        let representable = nanos % 10i32.pow(9 - u32::from(digits)) == 0;
        let digits = if representable { digits } else { Precision::minimal(nanos).digits.max(digits) };
        Precision { has_seconds: true, digits, leap: false }
    }
}

/// Order of a time of day, counting a leap second after second 59.
fn time_key(t: Time, p: Precision) -> (i8, i8, i8, bool, i32) {
    (t.hour(), t.minute(), t.second(), p.leap, t.subsec_nanosecond())
}

fn write_time(f: &mut fmt::Formatter<'_>, t: Time, p: Precision) -> fmt::Result {
    let sec = if p.leap { 60 } else { t.second() };
    write!(f, "{:02}:{:02}", t.hour(), t.minute())?;
    if p.has_seconds {
        write!(f, ":{sec:02}")?;
        if p.digits > 0 {
            let value = t.subsec_nanosecond() / 10i32.pow(9 - u32::from(p.digits));
            write!(f, ".{value:0width$}", width = usize::from(p.digits))?;
        }
    }
    Ok(())
}

fn write_date(f: &mut fmt::Formatter<'_>, d: Date) -> fmt::Result {
    write!(f, "{:04}{:02}{:02}", d.year(), d.month(), d.day())
}

/// Days from 1970-01-01 to `d` (proleptic Gregorian).
fn epoch_day(d: Date) -> i64 {
    let (y, m, day) = (i64::from(d.year()), i64::from(d.month()), i64::from(d.day()));
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Equality, ordering and hashing on one key, ignoring the precision.
macro_rules! compare_by {
    ($ty:ty, $key:expr) => {
        impl PartialEq for $ty {
            fn eq(&self, other: &Self) -> bool {
                $key(self) == $key(other)
            }
        }
        impl Eq for $ty {}
        impl PartialOrd for $ty {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for $ty {
            fn cmp(&self, other: &Self) -> Ordering {
                $key(self).cmp(&$key(other))
            }
        }
        impl Hash for $ty {
            fn hash<H: Hasher>(&self, state: &mut H) {
                $key(self).hash(state);
            }
        }
    };
}

/// `UTCTimestamp`: `YYYYMMDD-HH:MM:SS[.sss…]`, up to nanoseconds.
///
/// A leap second (`23:59:60`) is kept: [`datetime`](Self::datetime) reports it
/// as second 59, [`is_leap_second`](Self::is_leap_second) tells them apart, and
/// re-encoding writes 60 again.
#[derive(Clone, Copy, Debug)]
pub struct UtcTimestamp {
    datetime: DateTime,
    precision: Precision,
}

impl UtcTimestamp {
    /// A timestamp written with as many fractional digits as it needs (0, 3, 6 or 9).
    #[must_use]
    pub fn new(datetime: DateTime) -> Self {
        UtcTimestamp { datetime, precision: Precision::minimal(datetime.subsec_nanosecond()) }
    }

    /// A timestamp written with `digits` fractional digits (at most 9), or more if needed.
    #[must_use]
    pub fn with_fraction_digits(datetime: DateTime, digits: u8) -> Self {
        UtcTimestamp { datetime, precision: Precision::at_least(digits, datetime.subsec_nanosecond()) }
    }

    /// Now, with millisecond precision.
    #[must_use]
    pub fn now() -> Self {
        let now = Offset::UTC.to_datetime(Timestamp::now());
        let millis = now.subsec_nanosecond() / 1_000_000 * 1_000_000;
        let now = now.with().subsec_nanosecond(millis).build().unwrap_or(now);
        UtcTimestamp::with_fraction_digits(now, 3)
    }

    /// The date and time, in UTC.
    #[must_use]
    pub fn datetime(&self) -> DateTime {
        self.datetime
    }

    /// The instant. Fails only for dates jiff's `Timestamp` cannot hold (the last day of year 9999).
    ///
    /// # Errors
    ///
    /// When the date is out of `Timestamp`'s range.
    pub fn to_timestamp(&self) -> Result<Timestamp, jiff::Error> {
        Offset::UTC.to_timestamp(self.datetime)
    }

    /// Whether the second was written as 60.
    #[must_use]
    pub fn is_leap_second(&self) -> bool {
        self.precision.leap
    }

    /// Fractional digits it is written with.
    #[must_use]
    pub fn fraction_digits(&self) -> u8 {
        self.precision.digits
    }
}

impl From<DateTime> for UtcTimestamp {
    fn from(datetime: DateTime) -> Self {
        UtcTimestamp::new(datetime)
    }
}

impl From<Timestamp> for UtcTimestamp {
    fn from(timestamp: Timestamp) -> Self {
        UtcTimestamp::new(Offset::UTC.to_datetime(timestamp))
    }
}

compare_by!(UtcTimestamp, |t: &UtcTimestamp| (t.datetime.date(), time_key(t.datetime.time(), t.precision)));

impl FromStr for UtcTimestamp {
    type Err = ParseValueError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = |reason| ParseValueError::new("UTCTimestamp", reason);
        let mut c = Cursor::new(s);
        let date = c.date().map_err(err)?;
        if !c.eat(b'-') {
            return Err(err("expected '-' after the date"));
        }
        let (time, precision) = c.time(false).map_err(err)?;
        if !c.done() {
            return Err(err("unexpected characters after the time"));
        }
        Ok(UtcTimestamp { datetime: date.to_datetime(time), precision })
    }
}

impl fmt::Display for UtcTimestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_date(f, self.datetime.date())?;
        f.write_str("-")?;
        write_time(f, self.datetime.time(), self.precision)
    }
}

string_serde!(UtcTimestamp, "a UTCTimestamp (YYYYMMDD-HH:MM:SS[.sss])");

/// Time of day in `HH:MM:SS[.sss…]` form: `UTCTimeOnly` and `LocalMktTime`.
macro_rules! time_only {
    ($(#[$doc:meta])* $ty:ident, $what:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        pub struct $ty {
            time: Time,
            precision: Precision,
        }

        impl $ty {
            /// A time written with as many fractional digits as it needs (0, 3, 6 or 9).
            #[must_use]
            pub fn new(time: Time) -> Self {
                $ty { time, precision: Precision::minimal(time.subsec_nanosecond()) }
            }

            /// A time written with `digits` fractional digits (at most 9), or more if needed.
            #[must_use]
            pub fn with_fraction_digits(time: Time, digits: u8) -> Self {
                $ty { time, precision: Precision::at_least(digits, time.subsec_nanosecond()) }
            }

            /// The time of day (a leap second reads as second 59).
            #[must_use]
            pub fn time(&self) -> Time {
                self.time
            }

            /// Whether the second was written as 60.
            #[must_use]
            pub fn is_leap_second(&self) -> bool {
                self.precision.leap
            }
        }

        impl From<Time> for $ty {
            fn from(time: Time) -> Self {
                $ty::new(time)
            }
        }

        compare_by!($ty, |t: &$ty| time_key(t.time, t.precision));

        impl FromStr for $ty {
            type Err = ParseValueError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                let err = |reason| ParseValueError::new($what, reason);
                let mut c = Cursor::new(s);
                let (time, precision) = c.time(false).map_err(err)?;
                if !c.done() {
                    return Err(err("unexpected characters after the time"));
                }
                Ok($ty { time, precision })
            }
        }

        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_time(f, self.time, self.precision)
            }
        }

        string_serde!($ty, concat!("a ", $what, " (HH:MM:SS[.sss])"));
    };
}

time_only!(
    /// `UTCTimeOnly`: `HH:MM:SS[.sss…]` in UTC.
    UtcTimeOnly,
    "UTCTimeOnly"
);
time_only!(
    /// `LocalMktTime`: `HH:MM:SS[.sss…]` in the market's local time zone.
    LocalMktTime,
    "LocalMktTime"
);

/// Calendar date in `YYYYMMDD` form: `UTCDateOnly`, `LocalMktDate`.
macro_rules! date_only {
    ($(#[$doc:meta])* $ty:ident, $what:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $ty(pub Date);

        impl From<Date> for $ty {
            fn from(date: Date) -> Self {
                $ty(date)
            }
        }

        impl FromStr for $ty {
            type Err = ParseValueError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                let err = |reason| ParseValueError::new($what, reason);
                let mut c = Cursor::new(s);
                let date = c.date().map_err(err)?;
                if !c.done() {
                    return Err(err("unexpected characters after the date"));
                }
                Ok($ty(date))
            }
        }

        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_date(f, self.0)
            }
        }

        string_serde!($ty, concat!("a ", $what, " (YYYYMMDD)"));
    };
}

date_only!(
    /// `UTCDateOnly`: `YYYYMMDD` in UTC.
    UtcDateOnly,
    "UTCDateOnly"
);
date_only!(
    /// `LocalMktDate`: `YYYYMMDD` in the market's local time zone. Also FIX 4.0/4.1 `DATE`.
    LocalMktDate,
    "LocalMktDate"
);

/// How a UTC offset was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OffsetForm {
    /// `Z`
    Zulu,
    /// `+hh`
    Hours,
    /// `+hh:mm`
    HoursMinutes,
}

fn parse_offset(c: &mut Cursor<'_>) -> Result<(Offset, OffsetForm), &'static str> {
    if c.eat(b'Z') {
        return Ok((Offset::UTC, OffsetForm::Zulu));
    }
    let sign = if c.eat(b'+') {
        1
    } else if c.eat(b'-') {
        -1
    } else {
        return Err("expected a UTC offset: Z, +hh[:mm] or -hh[:mm]");
    };
    let hours = c.digits(2).ok_or("expected hh in the offset")?;
    let (minutes, form) = if c.eat(b':') {
        (c.digits(2).ok_or("expected mm in the offset")?, OffsetForm::HoursMinutes)
    } else {
        (0, OffsetForm::Hours)
    };
    if hours > 14 || minutes > 59 {
        return Err("offset out of range");
    }
    let offset = Offset::from_seconds(sign * (hours * 3600 + minutes * 60)).map_err(|_| "offset out of range")?;
    Ok((offset, form))
}

fn write_offset(f: &mut fmt::Formatter<'_>, offset: Offset, form: OffsetForm) -> fmt::Result {
    let secs = offset.seconds();
    let sign = if secs < 0 { '-' } else { '+' };
    let (h, m) = (secs.abs() / 3600, secs.abs() % 3600 / 60);
    match form {
        OffsetForm::Zulu if secs == 0 => f.write_str("Z"),
        OffsetForm::Hours if m == 0 => write!(f, "{sign}{h:02}"),
        _ => write!(f, "{sign}{h:02}:{m:02}"),
    }
}

/// `TZTimestamp`: `YYYYMMDD-HH:MM[:SS[.sss…]]` followed by `Z` or `±hh[:mm]`.
#[derive(Clone, Copy, Debug)]
pub struct TzTimestamp {
    datetime: DateTime,
    offset: Offset,
    precision: Precision,
    form: OffsetForm,
}

impl TzTimestamp {
    /// A local date and time at `offset`, written with seconds, as many
    /// fractional digits as it needs, and `±hh:mm`.
    #[must_use]
    pub fn new(datetime: DateTime, offset: Offset) -> Self {
        TzTimestamp {
            datetime,
            offset,
            precision: Precision::minimal(datetime.subsec_nanosecond()),
            form: OffsetForm::HoursMinutes,
        }
    }

    /// The local date and time (a leap second reads as second 59).
    #[must_use]
    pub fn datetime(&self) -> DateTime {
        self.datetime
    }

    /// The UTC offset it was written with.
    #[must_use]
    pub fn offset(&self) -> Offset {
        self.offset
    }

    /// The instant.
    ///
    /// # Errors
    ///
    /// When the instant is out of `Timestamp`'s range (around the first and last days of years ±9999).
    pub fn to_timestamp(&self) -> Result<Timestamp, jiff::Error> {
        self.offset.to_timestamp(self.datetime)
    }

    /// Whether the second was written as 60.
    #[must_use]
    pub fn is_leap_second(&self) -> bool {
        self.precision.leap
    }

    /// Seconds since the Unix epoch (ignoring the leap second), for ordering.
    fn utc_second(&self) -> i64 {
        let t = self.datetime.time();
        epoch_day(self.datetime.date()) * 86_400
            + i64::from(t.hour()) * 3600
            + i64::from(t.minute()) * 60
            + i64::from(t.second())
            - i64::from(self.offset.seconds())
    }
}

impl From<&ZonedDateTime> for TzTimestamp {
    fn from(zoned: &ZonedDateTime) -> Self {
        TzTimestamp::new(zoned.datetime(), zoned.offset())
    }
}

impl From<ZonedDateTime> for TzTimestamp {
    fn from(zoned: ZonedDateTime) -> Self {
        TzTimestamp::from(&zoned)
    }
}

compare_by!(TzTimestamp, |t: &TzTimestamp| (t.utc_second(), t.precision.leap, t.datetime.subsec_nanosecond()));

impl FromStr for TzTimestamp {
    type Err = ParseValueError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = |reason| ParseValueError::new("TZTimestamp", reason);
        let mut c = Cursor::new(s);
        let date = c.date().map_err(err)?;
        if !c.eat(b'-') {
            return Err(err("expected '-' after the date"));
        }
        let (time, precision) = c.time(true).map_err(err)?;
        let (offset, form) = parse_offset(&mut c).map_err(err)?;
        if !c.done() {
            return Err(err("unexpected characters after the offset"));
        }
        Ok(TzTimestamp { datetime: date.to_datetime(time), offset, precision, form })
    }
}

impl fmt::Display for TzTimestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_date(f, self.datetime.date())?;
        f.write_str("-")?;
        write_time(f, self.datetime.time(), self.precision)?;
        write_offset(f, self.offset, self.form)
    }
}

string_serde!(TzTimestamp, "a TZTimestamp (YYYYMMDD-HH:MM[:SS[.sss]] and Z or ±hh[:mm])");

/// `TZTimeOnly`: `HH:MM[:SS[.sss…]]` followed by `Z` or `±hh[:mm]`.
#[derive(Clone, Copy, Debug)]
pub struct TzTimeOnly {
    time: Time,
    offset: Offset,
    precision: Precision,
    form: OffsetForm,
}

impl TzTimeOnly {
    /// A time written with seconds, as many fractional digits as it needs, and `±hh:mm`.
    #[must_use]
    pub fn new(time: Time, offset: Offset) -> Self {
        TzTimeOnly {
            time,
            offset,
            precision: Precision::minimal(time.subsec_nanosecond()),
            form: OffsetForm::HoursMinutes,
        }
    }

    /// The local time of day (a leap second reads as second 59).
    #[must_use]
    pub fn time(&self) -> Time {
        self.time
    }

    /// The UTC offset.
    #[must_use]
    pub fn offset(&self) -> Offset {
        self.offset
    }

    /// The time of day in UTC (wrapping around midnight).
    #[must_use]
    pub fn utc_time(&self) -> Time {
        self.time.wrapping_sub(SignedDuration::from_secs(i64::from(self.offset.seconds())))
    }

    /// Whether the second was written as 60.
    #[must_use]
    pub fn is_leap_second(&self) -> bool {
        self.precision.leap
    }
}

compare_by!(TzTimeOnly, |t: &TzTimeOnly| (time_key(t.utc_time(), t.precision), t.offset.seconds()));

impl FromStr for TzTimeOnly {
    type Err = ParseValueError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = |reason| ParseValueError::new("TZTimeOnly", reason);
        let mut c = Cursor::new(s);
        let (time, precision) = c.time(true).map_err(err)?;
        let (offset, form) = parse_offset(&mut c).map_err(err)?;
        if !c.done() {
            return Err(err("unexpected characters after the offset"));
        }
        Ok(TzTimeOnly { time, offset, precision, form })
    }
}

impl fmt::Display for TzTimeOnly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_time(f, self.time, self.precision)?;
        write_offset(f, self.offset, self.form)
    }
}

string_serde!(TzTimeOnly, "a TZTimeOnly (HH:MM[:SS[.sss]] and Z or ±hh[:mm])");

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip<T: FromStr + fmt::Display>(s: &str) -> String
    where
        T::Err: fmt::Debug,
    {
        s.parse::<T>().unwrap().to_string()
    }

    #[test]
    fn utc_timestamp() {
        for s in [
            "20261214-10:00:01",
            "20261214-10:00:01.250",
            "20261214-10:00:01.000",
            "20261214-10:00:01.123456789",
            "20161231-23:59:60.5",
        ] {
            assert_eq!(roundtrip::<UtcTimestamp>(s), s);
        }
        let leap: UtcTimestamp = "20161231-23:59:60".parse().unwrap();
        assert!(leap > "20161231-23:59:59.999".parse().unwrap());
        assert_eq!("20261214-10:00:01.250".parse::<UtcTimestamp>().unwrap(), "20261214-10:00:01.25".parse().unwrap());
        for bad in [
            "20261214-10:00",
            "20261314-10:00:01",
            "20261214 10:00:01",
            "20261214-10:00:01.",
            "20261214-10:00:01.1234567890",
            "20261214-25:00:01",
            "20261214-10:00:01Z",
        ] {
            assert!(bad.parse::<UtcTimestamp>().is_err(), "{bad}");
        }
        assert_eq!(
            UtcTimestamp::new("20261214-10:00:01.5".parse::<UtcTimestamp>().unwrap().datetime()).to_string(),
            "20261214-10:00:01.500"
        );
    }

    #[test]
    fn times_and_dates() {
        assert_eq!(roundtrip::<UtcTimeOnly>("10:00:01.007"), "10:00:01.007");
        assert_eq!(roundtrip::<LocalMktTime>("09:30:00"), "09:30:00");
        assert_eq!(roundtrip::<UtcDateOnly>("20261214"), "20261214");
        assert_eq!(roundtrip::<LocalMktDate>("20240229"), "20240229");
        assert!("20230229".parse::<LocalMktDate>().is_err());
        assert!("2026121".parse::<UtcDateOnly>().is_err());
        assert!("10:00".parse::<UtcTimeOnly>().is_err());
    }

    #[test]
    fn tz() {
        for s in [
            "20060901-07:39Z",
            "20060901-02:39-05",
            "20060901-15:39+08",
            "20060901-13:09+05:30",
            "20060901-07:39:12.123Z",
        ] {
            assert_eq!(roundtrip::<TzTimestamp>(s), s);
        }
        assert_eq!("20060901-07:39Z".parse::<TzTimestamp>().unwrap(), "20060901-02:39-05".parse().unwrap());
        for s in ["07:39Z", "02:39-05", "13:09:30+05:30"] {
            assert_eq!(roundtrip::<TzTimeOnly>(s), s);
        }
        assert!("20060901-07:39".parse::<TzTimestamp>().is_err());
        assert!("07:39+15".parse::<TzTimeOnly>().is_err());
        assert!("20161231-23:59:60+01".parse::<TzTimestamp>().unwrap() > "20161231-23:59:59.9+01".parse().unwrap());
        assert!("20161231-23:59:60+01".parse::<TzTimestamp>().unwrap() < "20170101-00:00:00+01".parse().unwrap());
    }

    #[test]
    fn jiff_interop() {
        let leap: UtcTimestamp = "20161231-23:59:60.5".parse().unwrap();
        assert!(leap.is_leap_second());
        assert_eq!(leap.datetime(), jiff::civil::date(2016, 12, 31).at(23, 59, 59, 500_000_000));
        let ts: UtcTimestamp = "20261214-10:00:01.250".parse().unwrap();
        assert_eq!(ts.to_timestamp().unwrap().to_string(), "2026-12-14T10:00:01.25Z");
        assert_eq!(UtcTimestamp::from(ts.to_timestamp().unwrap()), ts);
        assert!("99991231-23:00:00".parse::<UtcTimestamp>().unwrap().to_timestamp().is_err());
        let tz: TzTimestamp = "20060901-13:09+05:30".parse().unwrap();
        assert_eq!(tz.to_timestamp().unwrap().to_string(), "2006-09-01T07:39:00Z");
        assert_eq!(tz.offset().seconds(), 19_800);
        let t: TzTimeOnly = "01:00+02".parse().unwrap();
        assert_eq!(t.utc_time(), jiff::civil::time(23, 0, 0, 0));
        for (y, m, d) in [(1970, 1, 1), (2000, 2, 29), (1, 1, 1), (9999, 12, 31), (-44, 3, 15)] {
            let date = jiff::civil::date(y, m, d);
            let expected = date.since(jiff::civil::date(1970, 1, 1)).unwrap().get_days();
            assert_eq!(epoch_day(date), i64::from(expected), "{date}");
        }
    }
}
