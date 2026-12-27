//! The single values of an answer, each taken only in the shape that
//! server/hub-api/schema.json gives it.

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A string type that holds only what `$fits` accepts, unchanged.
macro_rules! shaped {
    ($(#[$doc:meta])* $name:ident, $fits:expr) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Serialize)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                let text = String::deserialize(from)?;
                let fits: fn(&str) -> bool = $fits;
                if !fits(&text) {
                    return Err(D::Error::custom("not the shape of this value"));
                }
                Ok($name(text))
            }
        }
    };
}

shaped!(
    /// The server's words. Shown as plain text, never as HTML.
    Text,
    |text| (1..=200).contains(&text.chars().count())
);
shaped!(Id, is_id);
shaped!(
    /// The server's one-use yes to one backup. It never reaches the window.
    Confirmation,
    |text| (32..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
);
shaped!(
    /// `HH:MM`, in UTC.
    TimeOfDay,
    |text| has_shape(text, "00:00") && number(text, 0..2) < 24 && number(text, 3..5) < 60
);

/// A time in UTC, such as `2026-05-30T16:30:00Z`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Time {
    text: String,
    seconds: i64,
}

impl Time {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Seconds since 1970, to count an age from `checked_at`.
    pub fn seconds(&self) -> i64 {
        self.seconds
    }
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        let seconds = seconds_since_1970(&text).ok_or_else(|| D::Error::custom("not a time"))?;
        Ok(Time { text, seconds })
    }
}

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.text)
    }
}

/// A whole number from `MIN` to `MAX`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "i64")]
pub struct Within<const MIN: i64, const MAX: i64>(i64);

pub type Percent = Within<0, 100>;
pub type Celsius = Within<-50, 150>;
/// Can pass 100.
pub type Wear = Within<0, 255>;

impl<const MIN: i64, const MAX: i64> Within<MIN, MAX> {
    pub fn get(self) -> i64 {
        self.0
    }
}

impl<const MIN: i64, const MAX: i64> TryFrom<i64> for Within<MIN, MAX> {
    type Error = &'static str;

    fn try_from(number: i64) -> Result<Self, Self::Error> {
        if !(MIN..=MAX).contains(&number) {
            return Err("out of range");
        }
        Ok(Within(number))
    }
}

/// 1 to 32 lowercase letters, digits and dashes, not starting with a dash.
fn is_id(id: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    (1..=32).contains(&id.len())
        && id.bytes().next().is_some_and(is_plain)
        && id.bytes().all(|byte| is_plain(byte) || byte == b'-')
}

/// Whether `text` is as long as `shape`, with a digit wherever that has a `0`
/// and the same character everywhere else.
fn has_shape(text: &str, shape: &str) -> bool {
    text.len() == shape.len()
        && text.bytes().zip(shape.bytes()).all(|(byte, wanted)| {
            if wanted == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == wanted
            }
        })
}

/// The digits at `range` of a text whose shape was checked.
fn number(text: &str, range: std::ops::Range<usize>) -> i64 {
    text[range]
        .bytes()
        .fold(0, |sum, digit| sum * 10 + i64::from(digit - b'0'))
}

/// None if the text is not a time that exists.
fn seconds_since_1970(text: &str) -> Option<i64> {
    if !has_shape(text, "0000-00-00T00:00:00Z") {
        return None;
    }
    let (year, month, day) = (number(text, 0..4), number(text, 5..7), number(text, 8..10));
    let (hour, minute, second) = (
        number(text, 11..13),
        number(text, 14..16),
        number(text, 17..19),
    );
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + i64::from(is_leap),
        _ => return None,
    };
    if !(1..=days_in_month).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Howard Hinnant's count of days, in which the year starts in March.
    let year = year - i64::from(month <= 2);
    let (era, year_of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_counted_in_seconds_since_1970() {
        for (text, seconds) in [
            ("1970-01-01T00:00:00Z", 0),
            ("1970-01-02T01:01:01Z", 90_061),
            ("2000-02-29T00:00:00Z", 951_782_400),
            ("2000-03-01T00:00:00Z", 951_868_800),
            ("2026-05-30T16:30:00Z", 1_780_158_600),
        ] {
            assert_eq!(seconds_since_1970(text), Some(seconds), "{text}");
        }
    }

    #[test]
    fn a_time_that_does_not_exist_is_refused() {
        for text in [
            "2026-05-30T16:30:00",
            "2026-05-30T16:30:00+00:00",
            "2026-05-30 16:30:00Z",
            "2026-5-30T16:30:00Z",
            "2026-00-30T16:30:00Z",
            "2026-13-30T16:30:00Z",
            "2026-05-00T16:30:00Z",
            "2026-04-31T16:30:00Z",
            "2026-02-29T16:30:00Z",
            "2100-02-29T16:30:00Z",
            "2026-05-30T24:00:00Z",
            "2026-05-30T16:60:00Z",
            "2026-05-30T16:30:60Z",
            "2026-05-30T16:30:00Z\n",
            "２026-05-30T16:30:00Z",
        ] {
            assert_eq!(seconds_since_1970(text), None, "{text:?}");
        }
    }
}
