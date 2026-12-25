//! Times, dates and durations as the app writes them, in the theme's tabular figures (every
//! face has them), so a running time or a column of durations never jitters.
//!
//! - [`clock`]: a duration or position, `m:ss` below an hour and `h:mm:ss` above
//!   (`bsp_model::time::TimeSpan`'s own form).
//! - [`date`]: a wall time in the user's time zone, `2026-11-06 21:30`.
//! - [`show`]: one of them painted as a label.

use bsp_model::time::{TimeSpan, WallTime};
use egui::{Color32, Response, Ui};
use ui_theme::theme::tokens::TypeRole;

/// `m:ss`, or `h:mm:ss` from an hour on.
pub fn clock(span: TimeSpan) -> String {
    span.to_string()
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

/// `text` (one of the forms above) as a label in tabular figures.
pub fn show(ui: &mut Ui, text: &str, color: Color32) -> Response {
    crate::elide::label(ui, text, TypeRole::Body, color)
}

#[cfg(test)]
mod tests {
    use bsp_model::time::WallTime;

    use super::date;

    #[test]
    fn dates_follow_the_time_zone() {
        // 2026-11-06 21:30:15 UTC.
        let moment = WallTime::from_unix_millis(1_794_000_615_250);
        assert_eq!(date(moment, 60), "2026-11-06 22:30");
    }
}
