//! Times, dates and durations as the app writes them, in the theme's tabular figures (every
//! face has them), so a running time or a column of durations never jitters.
//!
//! - [`clock`]: a duration or position, `m:ss` below an hour and `h:mm:ss` above
//!   (`bsp_model::time::TimeSpan`'s own form); [`precise`] adds the milliseconds for the editor.
//! - [`date`]: a wall time in the user's time zone, `2026-11-06 21:30`.
//! - [`relative`]: "just now", "5 min ago", "3 h ago", "2 d ago", then the date.
//! - [`show`]: one of them painted as a label.

use bsp_model::time::{TimeSpan, WallTime};
use egui::{Color32, Response, Ui};
use ui_theme::theme::tokens::TypeRole;

/// `m:ss`, or `h:mm:ss` from an hour on.
pub fn clock(span: TimeSpan) -> String {
    span.to_string()
}

/// `m:ss.mmm`: the editor's in and out points, exact to the millisecond.
pub fn precise(span: TimeSpan) -> String {
    let millis = span.as_millis().unsigned_abs() % 1000;
    let whole = TimeSpan::from_millis(span.as_millis() - span.as_millis() % 1000);
    let sign = if span.is_negative() && whole == TimeSpan::ZERO { "-" } else { "" };
    format!("{sign}{whole}.{millis:03}")
}

/// `2026-11-06 21:30` in local time at `offset_minutes` from UTC
/// (`ui_base::platform::utc_offset_minutes`).
pub fn date(moment: WallTime, offset_minutes: i32) -> String {
    let civil = moment.with_offset_minutes(offset_minutes).to_civil();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        civil.year, civil.month, civil.day, civil.hour, civil.minute
    )
}

/// How long ago `moment` was at `now`; the date for anything older than 30 days.
pub fn relative(moment: WallTime, now: WallTime, offset_minutes: i32) -> String {
    let seconds = (now.as_unix_millis() - moment.as_unix_millis()) / 1000;
    match seconds {
        ..60 => "just now".to_owned(),
        60..3_600 => format!("{}\u{a0}min ago", seconds / 60),
        3_600..86_400 => format!("{}\u{a0}h ago", seconds / 3_600),
        86_400..2_592_000 => format!("{}\u{a0}d ago", seconds / 86_400),
        _ => date(moment, offset_minutes),
    }
}

/// `text` (one of the forms above) as a label in tabular figures.
pub fn show(ui: &mut Ui, text: &str, color: Color32) -> Response {
    crate::elide::label(ui, text, TypeRole::Body, color)
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{TimeSpan, WallTime};

    use super::{clock, date, precise, relative};

    #[test]
    fn spans_read_as_clock_time_with_or_without_milliseconds() {
        assert_eq!(clock(TimeSpan::from_secs(125)), "2:05");
        assert_eq!(clock(TimeSpan::from_secs(3725)), "1:02:05");
        assert_eq!(precise(TimeSpan::from_millis(62_345)), "1:02.345");
        assert_eq!(precise(TimeSpan::from_millis(-250)), "-0:00.250");
    }

    #[test]
    fn dates_follow_the_time_zone_and_age() {
        // 2026-11-06 21:30:15 UTC.
        let moment = WallTime::from_unix_millis(1_794_000_615_250);
        assert_eq!(date(moment, 60), "2026-11-06 22:30");
        let later =
            |seconds: i64| WallTime::from_unix_millis(moment.as_unix_millis() + seconds * 1000);
        assert_eq!(relative(moment, later(30), 60), "just now");
        assert_eq!(relative(moment, later(45 * 60), 60), "45\u{a0}min ago");
        assert_eq!(relative(moment, later(3 * 3600), 60), "3\u{a0}h ago");
        assert_eq!(relative(moment, later(2 * 86_400), 60), "2\u{a0}d ago");
        assert_eq!(relative(moment, later(40 * 86_400), 60), "2026-11-06 22:30");
    }
}
