//! The values the pages' dropdowns and number boxes offer, and the words they show; the Quality
//! row's entries with what an hour of play takes are [`quality`].
//!
//! The page shows lengths and sizes as words in a dropdown ("2 minutes", "30 seconds", "20 GB",
//! "None"), so every such setting picks from a short list here. Every list stays inside the range
//! `Settings::normalized` keeps (the tests check each end against `limits`); a stored value off the
//! list (a hand-edited file) shows as its own words with no entry checked, and only a pick changes
//! it. The lists are our own numbers.
//!
//! A target's seconds before and after its event start at half a second, so their lists hold the
//! spans themselves ([`BEFORE`], [`AFTER`]) and read them to the millisecond ("1.5 s", "0.7 s");
//! every other length is whole seconds.
//!
//! Sizes count in binary gigabytes and say "GB", as Windows Explorer does, so the shipped
//! budgets (`ByteSize::from_gib`) read as the round numbers they are ("100 GB").
//!
//! **Keep the last** is the replay buffer's length ([`keep_the_last`]): Save clip keeps the clip
//! length, which the replay buffer bounds; while both are equal they stay equal, so "Keep the last
//! 5 minutes" also saves 5 minutes.

use bsp_i18n::{Text, language, t, text};
use bsp_model::settings::{CaptureSource, OutputResolution, RecordingSettings};
use bsp_model::time::{CivilTime, TimeSpan};
use bsp_model::units::ByteSize;

use super::limits;

pub mod quality;

/// Keep the last, in seconds (inside `limits::REPLAY_BUFFER_SECS`: 15 s to 20 min).
pub const KEEP_SECS: [u32; 10] = [15, 30, 60, 90, 120, 180, 300, 600, 900, 1200];
/// Clip length, up to the replay buffer.
pub const CLIP_SECS: [u32; 10] = [15, 30, 60, 90, 120, 180, 300, 600, 900, 1200];
/// Short clip length, up to the clip length.
pub const SHORT_SECS: [u32; 9] = [5, 10, 15, 20, 30, 45, 60, 90, 120];
/// The spans a target keeps before its event (inside `limits::PRE_ROLL_SECS`), written in
/// milliseconds.
pub const BEFORE: [TimeSpan; 17] = millis([
    0, 500, 1_000, 1_500, 2_000, 3_000, 5_000, 8_000, 10_000, 12_000, 15_000, 20_000, 30_000,
    45_000, 60_000, 90_000, 120_000,
]);
/// ... and after it (inside `limits::POST_ROLL_SECS`).
pub const AFTER: [TimeSpan; 13] = millis([
    0, 500, 1_000, 1_500, 2_000, 3_000, 4_000, 5_000, 8_000, 10_000, 15_000, 20_000, 30_000,
]);
/// "Join targets within": the fight span, up to 2 min and the replay buffer.
pub const JOIN_SECS: [u32; 7] = [0, 15, 30, 45, 60, 90, 120];
/// "Wait after the last": the watch, up to 1 min.
pub const WAIT_SECS: [u32; 8] = [0, 5, 10, 15, 20, 30, 45, 60];
/// "Pause between clips": the cooldown, up to 10 min.
pub const PAUSE_SECS: [u32; 6] = [0, 30, 60, 120, 300, 600];
/// "Auto clips per day", in GB: two steps above the shipped 100 GB, and down to 5 GB for short
/// clips at a low bitrate.
pub const DAILY_GB: [u64; 7] = [5, 10, 20, 50, 100, 200, 500];
/// The space auto clips and long recordings may take, in GB.
pub const BUDGET_GB: [u64; 9] = [25, 50, 100, 200, 300, 500, 1000, 1500, 2000];
/// "Delete old auto clips permanently": `None` never.
pub const AGE_DAYS: [Option<u32>; 5] = [None, Some(7), Some(30), Some(90), Some(365)];
/// The output sizes: the window's own, or scaled to a height.
pub const RESOLUTIONS: [OutputResolution; 4] = limits::RESOLUTIONS;
/// The frame rates the page offers (`normalized` keeps 30 to 240; a stored 165 selects none).
pub const FRAME_RATES: [u32; 5] = [30, 60, 120, 144, 240];

const GIB: u64 = 1 << 30;

/// `ms` milliseconds each, as spans.
const fn millis<const N: usize>(ms: [i64; N]) -> [TimeSpan; N] {
    let mut spans = [TimeSpan::ZERO; N];
    let mut at = 0;
    while at < N {
        spans[at] = TimeSpan::from_millis(ms[at]);
        at += 1;
    }
    spans
}

/// A list's words and the entry of the current value, if the list holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    /// What the dropdown shows: the current value's words.
    pub current: String,
    /// Each entry's words and the mark at its right end ("AV1"), the list's order.
    pub entries: Vec<(String, &'static str)>,
    pub selected: Option<usize>,
}

impl Choices {
    /// `values` as words, `current` among them or not.
    pub fn of<T: PartialEq>(values: &[T], current: &T, words: impl Fn(&T) -> String) -> Self {
        let entries = values.iter().map(|value| (words(value), "")).collect();
        let selected = values.iter().position(|value| value == current);
        Self { current: words(current), entries, selected }
    }
}

/// A length in words: "None", "0.5 seconds", "1 second", "30 seconds", "90 seconds", "2 minutes";
/// up to 90 s and off whole minutes in seconds, to the millisecond.
pub fn span_words(span: TimeSpan) -> String {
    match span.as_millis().max(0) {
        0 => t!("span.none").to_owned(),
        1_000 => t!("span.second").to_owned(),
        ms if ms <= 90_000 || ms % 60_000 != 0 => t!("span.seconds", count = seconds(span)),
        ms => t!("span.minutes", count = ms / 60_000),
    }
}

/// "12 s", "1.5 s": a target's seconds in its number box.
pub fn seconds_short(span: TimeSpan) -> String {
    format!("{} s", seconds(span))
}

/// The seconds of `span` as a number to the millisecond, without trailing zeros: "12", "0.5",
/// "0.25"; 0 for a negative span.
fn seconds(span: TimeSpan) -> String {
    let ms = span.as_millis().max(0);
    let (whole, part) = (ms / 1_000, ms % 1_000);
    if part == 0 {
        return whole.to_string();
    }
    let part = format!("{part:03}");
    format!("{whole}{}{}", language().decimal, part.trim_end_matches('0'))
}

/// A size in whole binary GB, "100 GB" (module doc).
pub fn size_words(size: ByteSize) -> String {
    format!("{} GB", gib(size))
}

/// `size` in whole binary GB, rounded.
pub fn gib(size: ByteSize) -> u64 {
    size.as_bytes().saturating_add(GIB / 2) / GIB
}

pub fn of_gib(gb: u64) -> ByteSize {
    ByteSize::from_gib(gb)
}

/// "Never", "After 7 days", "After 1 year".
pub fn age_words(days: Option<u32>) -> String {
    match days {
        None => t!("age.never").to_owned(),
        Some(365) => t!("age.year").to_owned(),
        Some(1) => t!("age.day").to_owned(),
        Some(days) => t!("age.days", days),
    }
}

/// The capture sources in the Record row's order, and their words.
pub const CAPTURES: [CaptureSource; 2] = [CaptureSource::GameWindow, CaptureSource::Monitor];
pub const CAPTURE_NAMES: [Text; 2] = [text!("capture.window"), text!("capture.monitor")];

/// What `capture` records, in the Record row's words ("Game window").
pub fn capture_words(capture: CaptureSource) -> &'static str {
    match capture {
        CaptureSource::GameWindow => CAPTURE_NAMES[0].get(),
        CaptureSource::Monitor => CAPTURE_NAMES[1].get(),
    }
}

/// "Same as the game", "1080p".
pub fn resolution_words(resolution: OutputResolution) -> String {
    match resolution {
        OutputResolution::Native => t!("resolution.native").to_owned(),
        OutputResolution::Height(height) => format!("{height}p"),
    }
}

/// The span's whole seconds and its list entry among `values`.
pub fn span_choices(values: &[u32], span: TimeSpan) -> Choices {
    Choices::of(values, &limits::secs(span), |secs| span_words(limits::span(*secs)))
}

/// A target's span before or after its event among `values` ([`BEFORE`], [`AFTER`]): the list
/// says "1.5 seconds", the number box "1.5 s"; a span off the list checks no entry.
pub fn roll_choices(values: &[TimeSpan], span: TimeSpan) -> Choices {
    Choices { current: seconds_short(span), ..Choices::of(values, &span, |span| span_words(*span)) }
}

/// A size list in GB.
pub fn size_choices(values: &[u64], size: ByteSize) -> Choices {
    let gb = gib(size);
    let mut choices = Choices::of(values, &gb, |gb| format!("{gb} GB"));
    choices.current = size_words(size);
    choices
}

/// The entries of `values` up to `top` (a clip length inside the replay buffer); the top itself
/// joins the list when it is off it, so the longest allowed length can always be chosen.
pub fn up_to(values: &[u32], top: u32) -> Vec<u32> {
    let mut kept: Vec<u32> = values.iter().copied().filter(|secs| *secs <= top).collect();
    if kept.last() != Some(&top) {
        kept.push(top);
    }
    kept
}

/// The user picked `secs` for Keep the last: the replay buffer takes it, and a clip length equal to
/// the old buffer follows it (module doc). `Settings::normalized` then keeps both clip lengths
/// inside a shorter buffer.
pub fn keep_the_last(recording: &mut RecordingSettings, secs: u32) {
    let buffer = limits::span(secs);
    if recording.clip_length == recording.replay_buffer {
        recording.clip_length = buffer;
    }
    recording.replay_buffer = buffer;
}

/// The months' names, January first.
const MONTHS: [Text; 12] = [
    text!("month.january"),
    text!("month.february"),
    text!("month.march"),
    text!("month.april"),
    text!("month.may"),
    text!("month.june"),
    text!("month.july"),
    text!("month.august"),
    text!("month.september"),
    text!("month.october"),
    text!("month.november"),
    text!("month.december"),
];

/// "8 November 2026".
pub fn date_words(date: CivilTime) -> String {
    let month =
        MONTHS.get(usize::from(date.month).saturating_sub(1)).map_or("", |month| month.get());
    t!("date.day", day = date.day, month, year = date.year)
}

#[cfg(test)]
mod tests {
    use bsp_model::game::GameId;
    use bsp_model::settings::Settings;
    use bsp_model::time::WallTime;

    use super::*;
    use crate::logic::rules;

    #[test]
    fn lengths_read_as_the_boards_words() {
        let words = |ms| span_words(TimeSpan::from_millis(ms));
        assert_eq!(words(0), "None");
        assert_eq!(words(500), "0.5 seconds");
        assert_eq!(words(1_000), "1 second");
        assert_eq!(words(1_500), "1.5 seconds");
        assert_eq!(words(30_000), "30 seconds");
        assert_eq!(words(60_000), "60 seconds");
        assert_eq!(words(90_000), "90 seconds");
        assert_eq!(words(120_000), "2 minutes");
        assert_eq!(words(120_500), "120.5 seconds");
        assert_eq!(words(150_000), "150 seconds");
        let short = |ms| seconds_short(TimeSpan::from_millis(ms));
        assert_eq!(
            [short(0), short(500), short(1_500), short(12_000)],
            ["0 s", "0.5 s", "1.5 s", "12 s"]
        );
        assert_eq!([short(700), short(250), short(1_005)], ["0.7 s", "0.25 s", "1.005 s"]);
        assert_eq!(short(-500), "0 s", "a negative span reads as none");
        assert_eq!(age_words(None), "Never");
        assert_eq!(size_words(ByteSize::from_gib(100)), "100 GB");
        assert_eq!(resolution_words(OutputResolution::Native), "Same as the game");
        // 2026-11-08 13:00 UTC.
        let build = WallTime::from_unix_millis(1_794_142_800_000).to_civil();
        assert_eq!(date_words(build), "8 November 2026");
    }

    #[test]
    fn the_keep_wait_pause_and_frame_rate_lists_stay_inside_what_normalized_keeps() {
        let in_range = |steps: limits::Steps, values: &[u32]| {
            values.iter().all(|value| steps.clamp(*value) == *value)
        };
        assert!(in_range(limits::REPLAY_BUFFER_SECS, &KEEP_SECS));
        assert!(in_range(limits::WATCH_SECS, &WAIT_SECS));
        assert!(in_range(limits::COOLDOWN_SECS, &PAUSE_SECS));
        let mut settings = Settings::default();
        settings.recording.frame_rate = FRAME_RATES[0];
        assert_eq!(settings.normalized().recording.frame_rate, FRAME_RATES[0]);
    }

    /// Each half second and every other roll comes back from `normalized` as it went in.
    #[test]
    fn every_roll_stays_exactly_as_normalized_keeps_it() {
        let cs2 = GameId::new("cs2");
        let normalized = |pre_roll, post_roll| {
            let mut settings = Settings::default();
            rules::edit(&mut settings.auto_clips, &cs2, |table| {
                let kill = table.target_mut("kill").expect("CS2 declares kills");
                (kill.enabled, kill.pre_roll, kill.post_roll) = (true, pre_roll, post_roll);
            });
            let table = rules::table(&settings.normalized().auto_clips, &cs2);
            let kill = table.target("kill").expect("CS2 declares kills");
            (kill.pre_roll, kill.post_roll)
        };
        for span in BEFORE {
            assert_eq!(normalized(span, TimeSpan::ZERO).0, span, "before {span:?}");
        }
        for span in AFTER {
            assert_eq!(normalized(TimeSpan::ZERO, span).1, span, "after {span:?}");
        }
    }

    #[test]
    fn a_roll_reads_as_stored_and_checks_its_entry_only() {
        let shown = |span: TimeSpan| {
            let choices = roll_choices(&BEFORE, span);
            (choices.current, choices.selected)
        };
        assert_eq!(shown(TimeSpan::from_millis(1_500)), ("1.5 s".to_owned(), Some(3)));
        assert_eq!(shown(TimeSpan::from_secs(120)), ("120 s".to_owned(), Some(16)));
        assert_eq!(shown(TimeSpan::from_millis(700)), ("0.7 s".to_owned(), None), "off the list");
        assert_eq!(
            shown(TimeSpan::from_secs(7)),
            ("7 s".to_owned(), None),
            "a whole second off it"
        );
    }

    #[test]
    fn a_value_off_the_list_shows_its_words_and_checks_nothing() {
        let choices = span_choices(&KEEP_SECS, TimeSpan::from_secs(150));
        assert_eq!((choices.current.as_str(), choices.selected), ("150 seconds", None));
        let choices = size_choices(&DAILY_GB, ByteSize::from_gib(20));
        assert_eq!((choices.current.as_str(), choices.selected), ("20 GB", Some(2)));
        // The shipped auto clips per day are an entry with room above it.
        let per_day = Settings::default().auto_clips.daily_budget(&GameId::new("cs2"));
        let shipped = size_choices(&DAILY_GB, per_day);
        assert_eq!((shipped.current.as_str(), shipped.selected), ("100 GB", Some(4)));
        assert_eq!(shipped.entries.last().map(|(words, _)| words.as_str()), Some("500 GB"));
        assert_eq!(up_to(&CLIP_SECS, 100), vec![15, 30, 60, 90, 100]);
        assert_eq!(up_to(&CLIP_SECS, 120), vec![15, 30, 60, 90, 120]);
    }

    #[test]
    fn keep_the_last_takes_a_clip_length_equal_to_it_along() {
        let mut recording = RecordingSettings::default();
        keep_the_last(&mut recording, 300);
        let secs = |span: TimeSpan| limits::secs(span);
        assert_eq!((secs(recording.replay_buffer), secs(recording.clip_length)), (300, 300));
        recording.clip_length = TimeSpan::from_secs(90);
        keep_the_last(&mut recording, 600);
        assert_eq!((secs(recording.replay_buffer), secs(recording.clip_length)), (600, 90));
    }
}
