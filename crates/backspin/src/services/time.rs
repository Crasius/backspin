//! Days and clock times as the user's PC shows them.
//!
//! ```ignore
//! clip.created.day().name()                  // Friday, 27 December
//! clip.created.clock()                       // 20:14
//! clip.created.when()                        // Today 20:14, Yesterday 20:14, 12 Dec 20:14
//! (clip.created - hours(5)).day()            // the evening it belongs to: a day turns at five
//! ```
//!
//! They are in the user's language, like everything `t!` says.

use std::fmt;

use backspin_contract::clip::Time;
use backspin_contract::op::{Answer, Question};

use crate::run;
use crate::words::t;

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
    /// As people say it: `Today 20:14`, `Yesterday 20:14`, `12 Dec 20:14`, `12 Dec 2025 20:14`.
    fn when(self) -> String;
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

    fn when(self) -> String {
        let (day, today) = (self.day(), crate::app::now().day());
        let clock = self.clock();
        match today.0 - day.0 {
            0 => t!("time.today", clock),
            1 => t!("time.yesterday", clock),
            _ => t!("time.at", day = day.short(today), clock),
        }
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
        let (_, month, day) = self.date();
        // The first day there is, 1 January 1970, was a Thursday.
        let weekday = match self.0.rem_euclid(7) {
            0 => t!("weekday.thursday"),
            1 => t!("weekday.friday"),
            2 => t!("weekday.saturday"),
            3 => t!("weekday.sunday"),
            4 => t!("weekday.monday"),
            5 => t!("weekday.tuesday"),
            _ => t!("weekday.wednesday"),
        };
        let month = match month {
            1 => t!("month.january"),
            2 => t!("month.february"),
            3 => t!("month.march"),
            4 => t!("month.april"),
            5 => t!("month.may"),
            6 => t!("month.june"),
            7 => t!("month.july"),
            8 => t!("month.august"),
            9 => t!("month.september"),
            10 => t!("month.october"),
            11 => t!("month.november"),
            _ => t!("month.december"),
        };
        t!("day.name", weekday, day, month)
    }

    /// `12 Dec`, with its year when that is not the one of `today`.
    fn short(self, today: Self) -> String {
        let ((year, month, day), (this_year, ..)) = (self.date(), today.date());
        let month = match month {
            1 => t!("month_short.january"),
            2 => t!("month_short.february"),
            3 => t!("month_short.march"),
            4 => t!("month_short.april"),
            5 => t!("month_short.may"),
            6 => t!("month_short.june"),
            7 => t!("month_short.july"),
            8 => t!("month_short.august"),
            9 => t!("month_short.september"),
            10 => t!("month_short.october"),
            11 => t!("month_short.november"),
            _ => t!("month_short.december"),
        };
        if year == this_year {
            t!("day.short", day, month)
        } else {
            t!("day.short_with_year", day, month, year)
        }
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
    #[test]
    fn a_day_of_another_year_says_its_year() {
        let today = Day(20_814);
        assert_eq!(Day(20_800).short(today), "13 Dec");
        assert_eq!(Day(19_782).short(today), "29 Feb 2024");
    }
}
