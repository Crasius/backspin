//! Days and clock times as the user's PC shows them.
//!
//! ```ignore
//! clip.created.day().name()                  // Friday, 27 December
//! clip.created.clock()                       // 20:14
//! (clip.created - hours(5)).day()            // the evening it belongs to: a day turns at five
//! ```

use std::fmt;

use backspin_contract::clip::Time;
use backspin_contract::op::{Answer, Question};

use crate::run;

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

/// A day of the user's calendar. It is written `2026-12-27`, which sorts and is a good key;
/// [`Day::name`] is for people.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Day(i64);

/// What a [`Time`] is on the user's PC.
pub trait TimeExt {
    fn day(self) -> Day;
    /// `20:14`
    fn clock(self) -> String;
}

/// The time as if the PC stood in UTC.
fn local(time: Time) -> i64 {
    let ahead = match run::ask(Question::Offset(time)) {
        Answer::Offset(minutes) => i64::from(minutes),
        _ => 0,
    };
    time.0 + ahead * MINUTE
}

impl TimeExt for Time {
    fn day(self) -> Day {
        Day(local(self).div_euclid(DAY))
    }

    fn clock(self) -> String {
        let minutes = local(self).rem_euclid(DAY) / MINUTE;
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    }
}

impl Day {
    /// Year, month and day, each as people count them.
    pub fn date(self) -> (i64, u8, u8) {
        // Howard Hinnant's `civil_from_days`: a year that begins in March has its leap day last.
        let days = self.0 + 719_468;
        let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
        let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        let year = year + era * 400 + i64::from(month <= 2);
        (year, small(month), small(day))
    }

    /// `Friday, 27 December`
    pub fn name(self) -> String {
        const WEEK: [&str; 7] =
            ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let (_, month, day) = self.date();
        // The first day there is, 1 January 1970, was a Thursday.
        let weekday = WEEK.get(usize::from(small(self.0.rem_euclid(7)))).unwrap_or(&"");
        let month = MONTHS.get(usize::from(month) - 1).unwrap_or(&"");
        format!("{weekday}, {day} {month}")
    }
}

fn small(number: i64) -> u8 {
    u8::try_from(number).unwrap_or_default()
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.date();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::Day;

    #[test]
    fn a_day_has_its_date_and_its_name() {
        let days = [
            (0, "1970-01-01", "Thursday, 1 January"),
            (19_782, "2024-02-29", "Thursday, 29 February"),
            (20_814, "2026-12-27", "Sunday, 27 December"),
            (-1, "1969-12-31", "Wednesday, 31 December"),
        ];
        for (day, date, name) in days {
            assert_eq!((Day(day).to_string().as_str(), Day(day).name().as_str()), (date, name));
        }
    }
}
