//! The words of the headers and the side panels, made once per clip, never per frame (UR-02).
//!
//! - **The meta line** after the Viewer's title: the game and when the clip was made, `Counter-
//!   Strike 2, yesterday 23:06`; the day reads "today" and "yesterday" in the user's time zone, the
//!   date before that.
//! - **Previous and Next** follow the library's order, which the app hands in with the clip: each
//!   button's tooltip names the clip it opens and its key; at either end of the library the button
//!   stays, greyed, and says why.
//! - **Saved by** names how the clip was made and its events, "Auto clip, 3 kills, 2 headshots"
//!   (`bsp_model::clip::title`, the one home of that rule).
//! - **New size** is Trim's estimate of the kept part's file: the clip's size in the share of its
//!   length that is kept, in two figures, "about 210 MB". The audio tracks Trim leaves out are
//!   not taken off: at the recorder's rates they are well under a hundredth of a clip.

use bsp_i18n::t;
use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;
use ui_widgets::time_text;

/// One day in milliseconds.
const DAY_MILLIS: i64 = 86_400_000;

/// Which neighbour a button or key opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Previous,
    Next,
}

impl Step {
    /// The button's accessible name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Previous => t!("neighbours.previous"),
            Self::Next => t!("neighbours.next"),
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Previous => "Left",
            Self::Next => "Right",
        }
    }

    /// The slot of this neighbour in the session's pair.
    pub const fn slot(self) -> usize {
        match self {
            Self::Previous => 0,
            Self::Next => 1,
        }
    }
}

/// The tooltip of the Previous or Next button: the clip it opens and its key, or why it does not
/// act when `title` is `None` (the open clip is the first or last of the library).
pub fn neighbour_tip(step: Step, title: Option<&str>) -> String {
    match (step, title) {
        (Step::Previous, Some(title)) => t!("neighbours.previous_tip", title),
        (Step::Next, Some(title)) => t!("neighbours.next_tip", title),
        (Step::Previous, None) => t!("neighbours.no_previous").to_owned(),
        (Step::Next, None) => t!("neighbours.no_next").to_owned(),
    }
}

/// The meta line of a clip of `game` made at `created`, read at `now` in the user's time zone.
pub fn meta(game: &str, created: WallTime, now: WallTime, offset_minutes: i32) -> String {
    let local = |moment: WallTime| moment.with_offset_minutes(offset_minutes).to_civil();
    let made = local(created);
    let day = |moment: WallTime| {
        let civil = local(moment);
        (civil.year, civil.month, civil.day)
    };
    let made_day = (made.year, made.month, made.day);
    let yesterday = WallTime::from_unix_millis(now.as_unix_millis() - DAY_MILLIS);
    let time = format!("{:02}:{:02}", made.hour, made.minute);
    let is_today = made_day == day(now);
    let is_yesterday = made_day == day(yesterday);
    match (game.is_empty(), is_today, is_yesterday) {
        (false, true, _) => t!("made.game_today", game, time),
        (true, true, _) => t!("made.today", time),
        (false, _, true) => t!("made.game_yesterday", game, time),
        (true, _, true) => t!("made.yesterday", time),
        (false, ..) => format!("{game}, {}", time_text::date(created, offset_minutes)),
        (true, ..) => time_text::date(created, offset_minutes),
    }
}

/// Trim's header line: the clip's events ("3 kills, 2 headshots"), else how it was made.
pub fn events(sidecar: &Sidecar) -> String {
    sidecar.event_title().unwrap_or_else(|| sidecar.kind.label().to_owned())
}

/// The Viewer's "Saved by": how the clip was made, and its events when it has any.
pub fn saved_by(sidecar: &Sidecar) -> String {
    match sidecar.event_title() {
        Some(events) => saved_with(sidecar.kind, &events),
        None => sidecar.kind.label().to_owned(),
    }
}

/// "Saved by" of a clip made as `kind` with `events`.
pub fn saved_with(kind: ClipKind, events: &str) -> String {
    format!("{}, {events}", kind.label())
}

/// Trim's "New size" (module doc): `size` in the share `kept` of `whole`, in two figures.
pub fn new_size(size: ByteSize, kept: TimeSpan, whole: TimeSpan) -> String {
    let whole = whole.as_millis().max(1);
    let kept = kept.as_millis().clamp(0, whole);
    let bytes = u128::from(size.as_bytes()) * u128::try_from(kept).unwrap_or(0)
        / u128::try_from(whole).unwrap_or(1);
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    t!("trim.about", size = ByteSize::from_bytes(two_figures(bytes)).to_string())
}

/// `bytes` with all but its two leading figures of the unit it shows in set to zero.
fn two_figures(bytes: u64) -> u64 {
    // The unit ByteSize shows: whole MB and KB, tenths of a GB.
    let unit = match bytes {
        1_000_000_000.. => 100_000_000,
        1_000_000.. => 1_000_000,
        1000.. => 1000,
        _ => 1,
    };
    let shown = (bytes + unit / 2) / unit;
    let mut scale = 1;
    while shown / scale >= 100 {
        scale *= 10;
    }
    (shown + scale / 2) / scale * scale * unit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::export::tests::{marker, source};

    /// 2026-11-06 21:20 UTC, 22:20 at UTC+1.
    const MADE: i64 = 1_794_000_000_000;

    fn at(millis: i64) -> WallTime {
        WallTime::from_unix_millis(millis)
    }

    /// A clip saved as `kind` that holds one marker of each of `ids`.
    fn clip(kind: ClipKind, ids: &[&str]) -> Sidecar {
        let mut clip = source(kind);
        clip.keep_markers(ids.iter().map(|id| marker(id, 1_000)).collect());
        clip
    }

    #[test]
    fn the_meta_line_names_the_game_and_the_day_in_the_owners_time_zone() {
        let made = at(MADE);
        assert_eq!(meta("THE FINALS", made, at(MADE + 600_000), 60), "THE FINALS, today 22:20");
        // One hour past local midnight on the next day.
        let next_day = at(MADE + 3 * 3_600_000);
        assert_eq!(meta("THE FINALS", made, next_day, 60), "THE FINALS, yesterday 22:20");
        // The same instant is still "today" two time zones west.
        assert_eq!(meta("Valorant", made, next_day, -60), "Valorant, today 20:20");
        assert_eq!(meta("", made, next_day, -60), "Today 20:20", "a clip without a game");
        let later = at(MADE + 3 * DAY_MILLIS);
        assert_eq!(meta("Valorant", made, later, 60), "Valorant, 2026-11-06 22:20");
        assert_eq!(meta("", made, later, 60), "2026-11-06 22:20");
    }

    #[test]
    fn saved_by_names_the_kind_and_the_events() {
        let auto = clip(ClipKind::Auto, &["kill", "headshot", "kill", "headshot"]);
        assert_eq!(saved_by(&auto), "Auto clip, 4 kills, 2 headshots");
        assert_eq!(events(&auto), "4 kills, 2 headshots");
        let manual = clip(ClipKind::Manual, &[]);
        assert_eq!(saved_by(&manual), "Clip");
        assert_eq!(events(&manual), "Clip");
    }

    #[test]
    fn the_new_size_is_the_kept_share_in_two_figures() {
        let size = ByteSize::from_bytes(412_000_000);
        let whole = TimeSpan::from_secs(56);
        assert_eq!(new_size(size, TimeSpan::from_millis(28_700), whole), "about 210\u{a0}MB");
        assert_eq!(new_size(size, whole, whole), "about 410\u{a0}MB");
        assert_eq!(new_size(size, TimeSpan::from_secs(5), whole), "about 37\u{a0}MB");
        let large = ByteSize::from_bytes(1_480_000_000);
        assert_eq!(new_size(large, whole, whole), "about 1.5\u{a0}GB");
        assert_eq!(new_size(size, TimeSpan::from_secs(99), whole), "about 410\u{a0}MB", "capped");
        assert_eq!(new_size(size, TimeSpan::ZERO, TimeSpan::ZERO), "about 0\u{a0}B");
    }
}
