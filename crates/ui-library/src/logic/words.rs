//! The words tiles and headings show: a clip's title when the user gave none (from its events), a
//! day's name (the wall's heading, the sticky day line and the rail's bubble), its rail mark, a
//! clip count and a tile's meta line, in the language in use. Pure, so the rules are tested here; the derived view
//! ([`super::derived::ClipTexts`]) builds them once per change at most, never per frame (UR-02).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bsp_i18n::{Kept, kept, t};
use bsp_model::clip::Sidecar;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::library::{ScanNote, ScanProblem};

/// The clip's title as every program of Backspin says it ([`Sidecar::shown_title`]).
pub fn title(sidecar: &Sidecar) -> String {
    sidecar.shown_title()
}

/// The files the library left out by their folder, a sentence for each: what is the matter with a single
/// one, or how many there are.
pub fn left_out(notes: &[ScanNote]) -> Vec<(Kept, PathBuf)> {
    let mut folders: BTreeMap<&Path, Vec<&ScanNote>> = BTreeMap::new();
    for note in notes {
        folders.entry(note.path.parent().unwrap_or(&note.path)).or_default().push(note);
    }
    let named = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let said = |(folder, notes): (&Path, Vec<&ScanNote>)| {
        let name = notes.first().map(|own| named(&own.path)).unwrap_or_default();
        let said = match notes.as_slice() {
            [ScanNote { problem, .. }] => match problem {
                ScanProblem::Unreadable(_) => kept!("left_out.unreadable", name),
                ScanProblem::NotASidecar(_) => kept!("left_out.damaged", name),
                ScanProblem::VideoMissing => kept!("left_out.no_video", name),
                ScanProblem::DuplicateId(_) => kept!("left_out.twice", name),
                ScanProblem::SameName => kept!("left_out.same_name", name),
            },
            several => {
                kept!("left_out.several", count = several.len(), folder = named(folder), name)
            }
        };
        (said, folder.to_owned())
    };
    folders.into_iter().map(said).collect()
}

/// A local calendar day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(clippy::struct_field_names, reason = "year, month and day are the calendar's own names")]
pub struct Day {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl Day {
    /// The local day of `moment` at `offset_minutes` from UTC.
    pub fn of(moment: WallTime, offset_minutes: i32) -> Self {
        let civil = moment.with_offset_minutes(offset_minutes).to_civil();
        Self { year: civil.year, month: civil.month, day: civil.day }
    }

    /// Days since 1970-01-01 (Howard Hinnant's days-from-civil).
    fn number(self) -> i64 {
        let (month, day) = (i64::from(self.month), i64::from(self.day));
        let year = i64::from(self.year) - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// Days since the week's Monday.
    fn weekday(self) -> i64 {
        (self.number() + 3).rem_euclid(7)
    }
}

/// The rail's mark of a day: "Today", the weekday's short name ("Sat") within the last week, else
/// the month's ("Nov"). The short names are words of their own: not every language cuts the long
/// ones after three letters.
pub fn rail_label(day: Day, today: Day) -> &'static str {
    match today.number() - day.number() {
        0 => t!("day.today"),
        1..WEEK => weekday_short(day),
        _ => match day.month {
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
        },
    }
}

/// Whether `day` gets a rail mark of its own (within the last week) or shares its month's.
pub fn is_recent(day: Day, today: Day) -> bool {
    (0..WEEK).contains(&(today.number() - day.number()))
}

fn weekday_short(day: Day) -> &'static str {
    match day.weekday() {
        0 => t!("weekday_short.monday"),
        1 => t!("weekday_short.tuesday"),
        2 => t!("weekday_short.wednesday"),
        3 => t!("weekday_short.thursday"),
        4 => t!("weekday_short.friday"),
        5 => t!("weekday_short.saturday"),
        _ => t!("weekday_short.sunday"),
    }
}

/// "Thu to Fri": the days of a group over midnight. The day it stands under says the date.
pub fn both_days(first: Day, last: Day) -> String {
    t!("day.both", first = weekday_short(first), last = weekday_short(last))
}

/// "1 clip", "23 clips".
pub fn clips(count: usize) -> String {
    t!("clips", count)
}

/// The days back the rail marks one by one.
const WEEK: i64 = 7;

fn weekday(day: Day) -> &'static str {
    match day.weekday() {
        0 => t!("weekday.monday"),
        1 => t!("weekday.tuesday"),
        2 => t!("weekday.wednesday"),
        3 => t!("weekday.thursday"),
        4 => t!("weekday.friday"),
        5 => t!("weekday.saturday"),
        _ => t!("weekday.sunday"),
    }
}

fn month(day: Day) -> &'static str {
    match day.month {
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
    }
}

/// A day's one name, on the wall, the sticky day line and the rail's bubble alike: "Today",
/// "Yesterday", "Wednesday, 4 November" in this year, "4 November 2025" before.
pub fn day_label(day: Day, today: Day) -> String {
    let month = month(day);
    match today.number() - day.number() {
        0 => t!("day.today").to_owned(),
        1 => t!("day.yesterday").to_owned(),
        _ if day.year == today.year => {
            t!("day.this_year", weekday = weekday(day), day = day.day, month)
        }
        _ => t!("day.earlier", day = day.day, month, year = day.year),
    }
}

/// `21:30`: the local time of day `moment` was saved at.
pub fn time_of_day(moment: WallTime, offset_minutes: i32) -> String {
    let civil = moment.with_offset_minutes(offset_minutes).to_civil();
    format!("{:02}:{:02}", civil.hour, civil.minute)
}

/// When a clip was recorded, for the details panel: "Yesterday 23:06", "Friday, 6 November 23:06".
pub fn recorded(moment: WallTime, offset_minutes: i32, today: Day) -> String {
    let day = Day::of(moment, offset_minutes);
    t!("day.at", day = day_label(day, today), time = time_of_day(moment, offset_minutes))
}

/// A card's one meta line, "THE FINALS, 0:31, 22:38": the game, the clip's length and the local
/// time it was saved, joined by commas, never by a middle dot.
pub fn meta(game: &str, length: TimeSpan, saved: WallTime, offset_minutes: i32) -> String {
    format!("{game}, {length}, {}", time_of_day(saved, offset_minutes))
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::ClipKind;
    use bsp_model::time::{TimeSpan, WallTime};

    use super::{Day, day_label, meta, title};
    use crate::logic::tests::{clip, kill, marker};

    #[test]
    fn titles_come_from_the_owner_then_the_events_then_the_kind() {
        let titled = |kind, markers: &[_]| title(&clip(1, "cs2", kind, markers).sidecar);
        assert_eq!(titled(ClipKind::Manual, &[]), "Clip");
        assert_eq!(titled(ClipKind::Recording, &[]), "Recording");
        assert_eq!(titled(ClipKind::Auto, &[kill(true)]), "Headshot");
        assert_eq!(titled(ClipKind::Manual, &[marker("bookmark")]), "Bookmark");
        assert_eq!(titled(ClipKind::Auto, &[marker("death")]), "Auto clip");
        let mut own = clip(1, "cs2", ClipKind::Auto, &[kill(true)]);
        own.sidecar.title = Some("  Through the smoke ".to_owned());
        assert_eq!(title(&own.sidecar), "Through the smoke");
    }

    #[test]
    fn day_headers_name_today_yesterday_this_year_and_earlier() {
        let today = Day { year: 2026, month: 11, day: 6 };
        let label = |year, month, day| day_label(Day { year, month, day }, today);
        assert_eq!(label(2026, 11, 6), "Today");
        assert_eq!(label(2026, 11, 5), "Yesterday");
        assert_eq!(label(2026, 11, 4), "Wednesday, 4 November");
        assert_eq!(label(2026, 3, 1), "Sunday, 1 March");
        assert_eq!(label(2025, 12, 31), "31 December 2025");
        let new_year = Day { year: 2027, month: 1, day: 1 };
        assert_eq!(day_label(Day { year: 2026, month: 12, day: 31 }, new_year), "Yesterday");
    }

    #[test]
    fn the_meta_line_names_game_length_and_time_with_commas() {
        // 2026-11-07 21:38 UTC.
        let saved = WallTime::from_unix_millis(1_794_087_480_000);
        assert_eq!(
            meta("THE FINALS", TimeSpan::from_secs(31), saved, 60),
            "THE FINALS, 0:31, 22:38"
        );
        let long = TimeSpan::from_secs(3 * 3600 + 5 * 60 + 9);
        assert_eq!(meta("Counter-Strike 2", long, saved, 0), "Counter-Strike 2, 3:05:09, 21:38");
    }
}
