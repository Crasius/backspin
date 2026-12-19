//! The words tiles and headings show: a clip's title when the user gave none (from its events), a
//! day's name (the wall's heading, the sticky day line and the rail's bubble), its rail mark, a
//! clip count and a tile's meta line. Pure, so the rules are tested here; the derived view
//! ([`super::derived::ClipTexts`]) builds them once per library change, never per frame (UR-02).

use bsp_model::clip::Sidecar;
use bsp_model::time::{TimeSpan, WallTime};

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
const WEEKDAYS: [&str; 7] =
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// The user's title, else one from the clip's events ([`Sidecar::event_title`]), else the kind
/// ("Clip", "Recording").
pub fn title(sidecar: &Sidecar) -> String {
    if let Some(own) = sidecar.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        return own.to_owned();
    }
    sidecar.event_title().unwrap_or_else(|| sidecar.kind.label().to_owned())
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
}

/// The rail's mark of a day: "Today", the weekday's first three letters ("Sat") within the last
/// week, else the month's ("Nov").
pub fn rail_label(day: Day, today: Day) -> String {
    match today.number() - day.number() {
        0 => "Today".to_owned(),
        1..WEEK => weekday(day).chars().take(3).collect(),
        _ => month(day).chars().take(3).collect(),
    }
}

/// Whether `day` gets a rail mark of its own (within the last week) or shares its month's.
pub fn is_recent(day: Day, today: Day) -> bool {
    (0..WEEK).contains(&(today.number() - day.number()))
}

/// "1 clip", "23 clips".
pub fn clips(count: usize) -> String {
    if count == 1 { "1 clip".to_owned() } else { format!("{count} clips") }
}

/// The days back the rail marks one by one.
const WEEK: i64 = 7;

fn weekday(day: Day) -> &'static str {
    let index = usize::try_from((day.number() + 3).rem_euclid(7)).unwrap_or_default();
    WEEKDAYS.get(index).copied().unwrap_or_default()
}

fn month(day: Day) -> &'static str {
    MONTHS.get(usize::from(day.month).saturating_sub(1)).copied().unwrap_or_default()
}

/// A day's one name, on the wall, the sticky day line and the rail's bubble alike: "Today",
/// "Yesterday", "Wednesday, 4 November" in this year, "4 November 2025" before.
pub fn day_label(day: Day, today: Day) -> String {
    let month = month(day);
    match today.number() - day.number() {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        _ if day.year == today.year => format!("{}, {} {month}", weekday(day), day.day),
        _ => format!("{} {month} {}", day.day, day.year),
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
    format!("{} {}", day_label(day, today), time_of_day(moment, offset_minutes))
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

    use super::{Day, clips, day_label, meta, rail_label, time_of_day, title};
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
    fn days_and_times_follow_the_local_offset() {
        // 2026-11-06 23:30 UTC.
        let moment = WallTime::from_unix_millis(1_794_007_800_000);
        assert_eq!(Day::of(moment, 0), Day { year: 2026, month: 11, day: 6 });
        assert_eq!(Day::of(moment, 60), Day { year: 2026, month: 11, day: 7 });
        assert_eq!(time_of_day(moment, 60), "00:30");
        assert_eq!(time_of_day(moment, -90), "22:00");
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
        assert!(!meta("X", long, saved, 0).contains('\u{b7}'), "never a middle dot");
    }

    #[test]
    fn days_have_one_name_and_the_rail_shortens_it() {
        // Sunday 8 November 2026.
        let today = Day { year: 2026, month: 11, day: 8 };
        let back = |days: u8| Day { year: 2026, month: 11, day: 8 - days };
        assert_eq!(day_label(back(3), today), "Thursday, 5 November", "three days back");
        assert_eq!(rail_label(today, today), "Today");
        assert_eq!(rail_label(back(1), today), "Sat");
        assert_eq!(rail_label(back(6), today), "Mon");
        assert_eq!(rail_label(Day { year: 2026, month: 10, day: 20 }, today), "Oct");
        assert_eq!((clips(1), clips(23)), ("1 clip".to_owned(), "23 clips".to_owned()));
    }
}
