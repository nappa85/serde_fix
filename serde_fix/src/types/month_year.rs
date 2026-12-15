use std::fmt;
use std::str::FromStr;

use jiff::civil::Date;

use super::{ParseValueError, string_serde};

/// `MonthYear`: `YYYYMM`, `YYYYMMDD` or `YYYYMMwN` (week 1 to 5 of the month).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MonthYear {
    /// `YYYYMM`
    Month {
        /// Year.
        year: u16,
        /// Month, 1 to 12.
        month: u8,
    },
    /// `YYYYMMDD`
    Day(Date),
    /// `YYYYMMwN`
    Week {
        /// Year.
        year: u16,
        /// Month, 1 to 12.
        month: u8,
        /// Week of the month, 1 to 5.
        week: u8,
    },
}

impl FromStr for MonthYear {
    type Err = ParseValueError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = |reason| ParseValueError::new("MonthYear", reason);
        let bytes = s.as_bytes();
        // At most 4 digits: always fits in a u16.
        let num = |range: std::ops::Range<usize>| -> Option<u16> {
            let part = bytes.get(range)?;
            part.iter().all(u8::is_ascii_digit).then(|| part.iter().fold(0, |acc, d| acc * 10 + u16::from(d - b'0')))
        };
        let small = |range| num(range).and_then(|v| u8::try_from(v).ok());
        let (Some(year), Some(month)) = (num(0..4), small(4..6)) else {
            return Err(err("expected YYYYMM"));
        };
        if !(1..=12).contains(&month) {
            return Err(err("month out of range"));
        }
        match bytes.len() {
            6 => Ok(MonthYear::Month { year, month }),
            8 if bytes[6] == b'w' => match small(7..8) {
                Some(week @ 1..=5) => Ok(MonthYear::Week { year, month, week }),
                _ => Err(err("week must be 1 to 5")),
            },
            8 => {
                let day = small(6..8).ok_or_else(|| err("expected YYYYMMDD"))?;
                let (Ok(year), Ok(month), Ok(day)) = (i16::try_from(year), i8::try_from(month), i8::try_from(day))
                else {
                    return Err(err("no such date"));
                };
                Date::new(year, month, day).map(MonthYear::Day).map_err(|_| err("no such date"))
            }
            _ => Err(err("expected YYYYMM, YYYYMMDD or YYYYMMwN")),
        }
    }
}

impl fmt::Display for MonthYear {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MonthYear::Month { year, month } => write!(f, "{year:04}{month:02}"),
            MonthYear::Day(date) => write!(f, "{:04}{:02}{:02}", date.year(), date.month(), date.day()),
            MonthYear::Week { year, month, week } => write!(f, "{year:04}{month:02}w{week}"),
        }
    }
}

string_serde!(MonthYear, "a MonthYear (YYYYMM, YYYYMMDD or YYYYMMwN)");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_year() {
        for s in ["202612", "20261218", "202612w3"] {
            assert_eq!(s.parse::<MonthYear>().unwrap().to_string(), s);
        }
        for bad in ["2026", "202613", "202612w6", "20261232", "2026121", "202612x3"] {
            assert!(bad.parse::<MonthYear>().is_err(), "{bad}");
        }
    }
}
