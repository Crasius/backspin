//! The value ranges the controls offer and the input they refuse.
//!
//! Every range that `Settings::normalized` clamps is the same here (the test below checks each end
//! against it), so a control never offers a value that the next save would change behind the user's
//! back; the view also runs `normalized` after every change, which is what keeps the clip lengths
//! inside a shorter replay buffer. Where `normalized` sets no range (the storage budgets, the age
//! limit, the presets of the segmented choices) the numbers are our own.
//!
//! Text input (the CS2 port, the clips folder) is checked when the user commits it (Enter or
//! leaving the field), never per keystroke, and a refusal says what to enter instead.

use std::ops::RangeInclusive;
use std::path::PathBuf;

use bsp_model::settings::OutputResolution;
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};

/// Whole steps on a slider: from `low` to `high` in steps of `step` (seconds, Mbps, GB, a level).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Steps {
    pub low: u32,
    pub high: u32,
    pub step: u32,
}

impl Steps {
    pub const fn new(low: u32, high: u32, step: u32) -> Self {
        Self { low, high, step }
    }

    /// The same steps up to `high` (a clip is at most as long as the buffer).
    #[must_use]
    pub const fn up_to(self, high: u32) -> Self {
        Self { high, ..self }
    }

    /// The slider's range and its key step.
    pub fn slider(self) -> (RangeInclusive<f32>, f32) {
        (to_f32(self.low)..=to_f32(self.top()), to_f32(self.step.max(1)))
    }

    /// The step nearest `value` inside the range; the top end itself once `value` reaches it,
    /// also when the top is not a whole number of steps from the bottom.
    pub fn snap(self, value: f32) -> u32 {
        let (low, high) = (f64::from(self.low), f64::from(self.top()));
        let value = f64::from(value).clamp(low, high);
        if value >= high {
            return self.top();
        }
        let step = f64::from(self.step.max(1));
        whole((low + ((value - low) / step).round() * step).min(high))
    }

    /// `value` inside the range.
    pub fn clamp(self, value: u32) -> u32 {
        value.clamp(self.low, self.top())
    }

    /// The whole number nearest `value` inside the range, on the steps or not: what a slider
    /// shows, so a hand-edited value off the steps reads as it is.
    pub fn round(self, value: f32) -> u32 {
        whole(f64::from(value).clamp(f64::from(self.low), f64::from(self.top())))
    }

    fn top(self) -> u32 {
        self.high.max(self.low)
    }
}

fn to_f32(value: u32) -> f32 {
    ui_theme::narrow(f64::from(value))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped into a u32 range before it is rounded"
)]
fn whole(value: f64) -> u32 {
    value.round() as u32
}

/// The frame rates the segmented choice offers; `normalized` keeps 30 to 240.
pub const FRAME_RATES: [u32; 6] = [30, 60, 120, 144, 165, 240];
/// The output sizes: the window's own, or scaled to a height.
pub const RESOLUTIONS: [OutputResolution; 4] = [
    OutputResolution::Native,
    OutputResolution::Height(1080),
    OutputResolution::Height(1440),
    OutputResolution::Height(2160),
];
pub const BITRATE_MBPS: Steps = Steps::new(5, 400, 5);
/// Constant quality as the user sees it, 1 smallest to 51 sharpest (`RateControl::score`).
pub const QUALITY: Steps = Steps::new(1, 51, 1);
pub const REPLAY_BUFFER_SECS: Steps = Steps::new(15, 20 * 60, 15);
/// A clip and a short clip: 5 s up to the buffer (or the clip), in steps of 5 s.
const CLIP_SECS: Steps = Steps::new(5, 5, 5);
pub const PRE_ROLL_SECS: Steps = Steps::new(0, 120, 1);
pub const POST_ROLL_SECS: Steps = Steps::new(0, 30, 1);
/// The fight length up to 2 min; [`fight_span`] caps it at the replay buffer.
const FIGHT_SPAN_SECS: Steps = Steps::new(0, 120, 5);
pub const WATCH_SECS: Steps = Steps::new(0, 60, 1);
pub const COOLDOWN_SECS: Steps = Steps::new(0, 600, 5);
/// The AAC-LC rates Media Foundation documents; `normalized` keeps 96 to 192.
pub const AUDIO_KBPS: [u32; 4] = [96, 128, 160, 192];
/// Storage budgets per kind, in decimal GB as Explorer counts (our own range).
pub const BUDGET_GB: Steps = Steps::new(10, 2000, 10);
/// The auto clips of one day, in decimal GB (our own range).
pub const DAILY_BUDGET_GB: Steps = Steps::new(1, 500, 1);
/// The age limits offered; `None` keeps clips until a budget needs the room.
pub const MAX_AGE_DAYS: [Option<u32>; 5] = [None, Some(7), Some(30), Some(90), Some(365)];
/// Ports below this are left to Windows services; `normalized` resets them.
pub const LOWEST_PORT: u16 = 1024;

const GB: u64 = 1_000_000_000;

/// The clip lengths a replay buffer of `buffer` allows.
pub fn clip_length(buffer: TimeSpan) -> Steps {
    CLIP_SECS.up_to(secs(buffer))
}

/// The short clip lengths a clip of `clip` allows.
pub fn short_clip_length(clip: TimeSpan) -> Steps {
    CLIP_SECS.up_to(secs(clip))
}

/// The fight lengths a replay buffer of `buffer` allows: up to 2 min, never past the buffer.
pub fn fight_span(buffer: TimeSpan) -> Steps {
    FIGHT_SPAN_SECS.up_to(secs(buffer).min(FIGHT_SPAN_SECS.high))
}

/// Whole seconds of `span`; 0 for a negative span.
pub fn secs(span: TimeSpan) -> u32 {
    u32::try_from((span.as_millis() / 1000).max(0)).unwrap_or(u32::MAX)
}

pub fn span(secs: u32) -> TimeSpan {
    TimeSpan::from_secs(i64::from(secs))
}

/// Whole Mbps of a video bitrate.
pub fn mbps(rate: Bitrate) -> u32 {
    rate.as_bps() / 1_000_000
}

/// Whole kbps of an audio bitrate.
pub fn kbps(rate: Bitrate) -> u32 {
    rate.as_bps() / 1000
}

/// `size` in whole decimal GB, rounded.
pub fn gb(size: ByteSize) -> u32 {
    u32::try_from(size.as_bytes().saturating_add(GB / 2) / GB).unwrap_or(u32::MAX)
}

pub fn of_gb(gb: u32) -> ByteSize {
    ByteSize::from_bytes(u64::from(gb).saturating_mul(GB))
}

/// Why a port was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortError {
    NotANumber,
    Reserved,
}

impl PortError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::NotANumber => "Enter a number from 1024 to 65535.",
            Self::Reserved => {
                "Ports below 1024 are left to Windows services. Use one from 1024 to 65535."
            }
        }
    }
}

/// The CS2 port the user typed.
pub fn parse_port(text: &str) -> Result<u16, PortError> {
    let port: u16 = text.trim().parse().map_err(|_| PortError::NotANumber)?;
    if port < LOWEST_PORT { Err(PortError::Reserved) } else { Ok(port) }
}

/// The port to offer when `port` is taken: the next one, wrapping to the lowest allowed.
pub fn next_port(port: u16) -> u16 {
    port.checked_add(1).map_or(LOWEST_PORT, |next| next.max(LOWEST_PORT))
}

/// Why a typed clips folder was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderRefusal {
    /// Not a full path (`bsp_store::AppPaths::with_storage` would ignore it).
    Relative,
    /// Inside `OneDrive` ([`bsp_store::check_clips_folder`]).
    OneDrive,
}

impl FolderRefusal {
    pub const fn message(self) -> &'static str {
        match self {
            Self::Relative => r"Enter a full path with its drive, like D:\Clips.",
            Self::OneDrive => bsp_store::InsideOneDrive::MESSAGE,
        }
    }
}

/// The clips folder the user typed: empty is the default folder; quotes around a pasted path are
/// dropped.
pub fn parse_folder(text: &str) -> Result<Option<PathBuf>, FolderRefusal> {
    let trimmed = text.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(FolderRefusal::Relative);
    }
    bsp_store::check_clips_folder(&path).map_err(|_| FolderRefusal::OneDrive)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use bsp_model::game::GameId;
    use bsp_model::settings::{RateControl, RuleTable, Settings, Target};

    use super::*;
    use crate::logic::rules;

    type Set = fn(&mut Settings, u32);
    type Get = fn(&Settings) -> u32;

    /// The game whose rules the probes change; the ranges are the same for every game.
    fn game() -> GameId {
        GameId::new("cs2")
    }

    /// Changes the game's rules.
    fn edit(settings: &mut Settings, change: impl FnOnce(&mut RuleTable)) {
        rules::edit(&mut settings.auto_clips, &game(), change);
    }

    /// Changes the game's Kill target, whose roll ranges every target shares.
    fn edit_kill(settings: &mut Settings, change: impl FnOnce(&mut Target)) {
        edit(settings, |table| change(table.target_mut("kill").expect("CS2 declares kills")));
    }

    /// The game's rules.
    fn table(settings: &Settings) -> RuleTable {
        rules::table(&settings.auto_clips, &game())
    }

    fn kill(settings: &Settings) -> Target {
        table(settings).target("kill").expect("CS2 declares kills").clone()
    }

    fn cases() -> [(&'static str, Steps, Set, Get); 8] {
        [
            (
                "frame rate",
                Steps::new(FRAME_RATES[0], FRAME_RATES[5], 1),
                |s, v| s.recording.frame_rate = v,
                |s| s.recording.frame_rate,
            ),
            (
                "replay buffer",
                REPLAY_BUFFER_SECS,
                |s, v| s.recording.replay_buffer = span(v),
                |s| secs(s.recording.replay_buffer),
            ),
            (
                "bitrate",
                BITRATE_MBPS,
                |s, v| s.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(v)),
                |s| match s.recording.rate_control {
                    RateControl::Bitrate(rate) => mbps(rate),
                    _ => u32::MAX,
                },
            ),
            (
                "quality",
                QUALITY,
                |s, v| s.recording.rate_control = RateControl::Quality(u8::try_from(v).unwrap()),
                |s| match s.recording.rate_control {
                    RateControl::Quality(level) => u32::from(level),
                    _ => u32::MAX,
                },
            ),
            (
                "pre-roll",
                PRE_ROLL_SECS,
                |s, v| edit_kill(s, |kill| kill.pre_roll = span(v)),
                |s| secs(kill(s).pre_roll),
            ),
            (
                "post-roll",
                POST_ROLL_SECS,
                |s, v| edit_kill(s, |kill| kill.post_roll = span(v)),
                |s| secs(kill(s).post_roll),
            ),
            (
                "fight span",
                FIGHT_SPAN_SECS,
                |s, v| edit(s, |rules| rules.fight_span = span(v)),
                |s| secs(table(s).fight_span),
            ),
            (
                "audio bitrate",
                Steps::new(AUDIO_KBPS[0], AUDIO_KBPS[3], 32),
                |s, v| s.audio.bitrate = Bitrate::from_kbps(v),
                |s| kbps(s.audio.bitrate),
            ),
        ]
    }

    /// A control offers exactly what `normalized` keeps: both ends stay, one past either end
    /// comes back to it. A change of the ranges in `bsp-model` fails here first.
    #[test]
    fn every_range_end_is_what_normalized_keeps() {
        let mut all = cases().to_vec();
        all.push((
            "cooldown",
            COOLDOWN_SECS,
            |s, v| edit(s, |rules| rules.cooldown = span(v)),
            |s| secs(table(s).cooldown),
        ));
        all.push((
            "watch",
            WATCH_SECS,
            |s, v| edit(s, |rules| rules.watch = span(v)),
            |s| secs(table(s).watch),
        ));
        for (name, steps, set, get) in all {
            let mut probes = vec![(steps.low, steps.low), (steps.high, steps.high)];
            probes.push((steps.high + 1, steps.high));
            if steps.low > 0 {
                probes.push((steps.low - 1, steps.low));
            }
            for (value, kept) in probes {
                let mut settings = Settings::default();
                // A long buffer and clip, so the clip lengths do not clamp the probe.
                settings.recording.replay_buffer = TimeSpan::from_secs(20 * 60);
                set(&mut settings, value);
                assert_eq!(get(&settings.normalized()), kept, "{name}: {value}");
            }
        }
    }

    #[test]
    fn clip_lengths_reach_up_to_the_buffer_as_normalized_clamps_them() {
        let mut settings = Settings::default();
        settings.recording.replay_buffer = TimeSpan::from_secs(45);
        settings.recording.clip_length = TimeSpan::from_secs(120);
        settings.recording.short_clip_length = TimeSpan::from_secs(90);
        let normalized = settings.normalized();
        let clip = clip_length(normalized.recording.replay_buffer);
        assert_eq!((clip.low, clip.high), (5, 45));
        assert_eq!(secs(normalized.recording.clip_length), clip.high);
        let short = short_clip_length(normalized.recording.clip_length);
        assert_eq!(secs(normalized.recording.short_clip_length), short.high);
    }

    #[test]
    fn the_fight_length_reaches_up_to_the_buffer_as_normalized_clamps_it() {
        for (buffer, top) in [(45, 45), (120, 120), (600, 120)] {
            let mut settings = Settings::default();
            settings.recording.replay_buffer = TimeSpan::from_secs(buffer);
            edit(&mut settings, |rules| rules.fight_span = TimeSpan::from_secs(600));
            let normalized = settings.normalized();
            let steps = fight_span(normalized.recording.replay_buffer);
            assert_eq!((steps.low, steps.high), (0, top), "{buffer} s");
            assert_eq!(secs(table(&normalized).fight_span), steps.high, "{buffer} s");
        }
    }

    #[test]
    fn a_slider_value_snaps_to_its_steps_and_reaches_an_odd_top() {
        let steps = Steps::new(5, 107, 5);
        assert_eq!(steps.snap(6.0), 5);
        assert_eq!(steps.snap(8.0), 10);
        assert_eq!(steps.snap(106.0), 105);
        assert_eq!(steps.snap(107.0), 107, "the top end itself");
        assert_eq!(steps.snap(-3.0), 5);
        assert_eq!(steps.snap(1e9), 107);
        assert_eq!(Steps::new(5, 5, 5).snap(5.0), 5, "a range of one value");
        assert_eq!(steps.clamp(500), 107);
        assert_eq!(Steps::new(10, 2000, 10).round(107.2), 107, "shown off the steps");
    }

    #[test]
    fn ports_below_1024_and_words_are_refused() {
        assert_eq!(parse_port(" 52318 "), Ok(52_318));
        assert_eq!(parse_port("80"), Err(PortError::Reserved));
        assert_eq!(parse_port("port"), Err(PortError::NotANumber));
        assert_eq!(parse_port("70000"), Err(PortError::NotANumber));
        assert_eq!(next_port(52_317), 52_318);
        assert_eq!(next_port(u16::MAX), LOWEST_PORT);
    }

    #[test]
    fn the_clips_folder_must_be_a_full_path_outside_onedrive_or_empty() {
        assert_eq!(parse_folder("  "), Ok(None));
        assert_eq!(parse_folder(r#""D:\Clips""#), Ok(Some(PathBuf::from(r"D:\Clips"))));
        let relative = Err(FolderRefusal::Relative);
        assert_eq!(parse_folder(r"Clips\cs2"), relative);
        assert_eq!(parse_folder(r"D:Clips"), relative, "no root after the drive");
        let inside = r"C:\Users\me\OneDrive - Contoso\Videos\Clips";
        assert_eq!(parse_folder(inside), Err(FolderRefusal::OneDrive));
        assert_eq!(FolderRefusal::OneDrive.message(), bsp_store::InsideOneDrive::MESSAGE);
    }
}
