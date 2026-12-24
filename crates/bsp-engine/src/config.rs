//! What a session takes from the settings: the effective settings of its game
//! (`bsp_model::settings::Settings::for_game`), derived when it starts and again when they change
//! under it ([`reaction`]). Every number here is our own and named; none is an external limit.
//!
//! - **Ring budget.** The video bitrate over the buffer length plus every audio track (the
//!   game's always, and each optional one turned on), with headroom for keyframe peaks
//!   and the ring's block tails. Constant quality has no bitrate, so it assumes one; the ring's
//!   span limit still holds it to the buffer length. The arithmetic is the model's
//!   (`RecordingSettings::buffer_bytes`), so the settings page shows the engine's number.
//! - **The hold** ([`ring_plan`]). A run whose game's match report runs holds a whole
//!   match: its ring's span is the longer of the user's buffer length and the report's
//!   (`bsp_integration::ReportDef::holds`), with the budget of that span, while the ring is in
//!   SSD mode (`crate::ring::spill`, A held ring). Everything else keeps the user's length:
//!   the settings a run runs on, its trigger policy, a manual clip's length and the disk check.
//! - **Disk low.** Free space of the clips volume below the larger of [`DISK_LOW_FLOOR`] and two
//!   ring budgets (one clip of the whole buffer, plus as much again for a recording).
//! - **Recording feeds.** The video feed holds [`VIDEO_FEED_SECONDS`] of the bitrate, between
//!   [`VIDEO_FEED_MIN`] and [`VIDEO_FEED_MAX`]: the disk may stall that long before a recording
//!   stops. The audio feed is [`AUDIO_FEED_BYTES`].
//! - **Capture.** `CaptureOptions::for_rate` of the output rate (half its period as WGC's delivery
//!   interval, `bsp_capture::session`, Rate) with the cursor from the settings.
//! - **Changes** ([`reaction`]). What the running session does when its game's effective settings
//!   change follows the model's classes (`bsp_model::settings::ChangeClass`): nothing for a value
//!   read at its next use, a restart for what the session was built on, and for the live ones the
//!   steps of a [`LiveChange`]: the encoder's rate control and its sharper regions, the
//!   ring's byte budget and span, the capture's cursor. The ring's budget follows the bitrate as well as the buffer length, so
//!   either one changes it. A rate control the running encoder refuses restarts the pipeline
//!   after all (`control::settings`, A change).

use bsp_audio::CaptureSource;
use bsp_capture::CaptureOptions;
use bsp_model::clip::AudioTrackKind;
use bsp_model::settings::{
    AudioSettings, ChangeClass, GameField, RateControl, RecordingSettings, Settings, SharpRegions,
    change_class,
};
use bsp_model::time::TimeSpan;
use bsp_model::units::{ByteSize, FrameRate};

/// The least free space that is not "disk low".
pub(crate) const DISK_LOW_FLOOR: ByteSize = ByteSize::from_gib(5);
pub(crate) const VIDEO_FEED_SECONDS: u64 = 4;
pub(crate) const VIDEO_FEED_MIN: usize = 32 << 20;
pub(crate) const VIDEO_FEED_MAX: usize = 256 << 20;
pub(crate) const AUDIO_FEED_BYTES: usize = 2 << 20;

/// The constant output rate (PL-05); a zero setting counts as 1 fps.
pub(crate) fn frame_rate(recording: &RecordingSettings) -> FrameRate {
    FrameRate::fps(recording.frame_rate.max(1))
}

/// How the session captures (module doc, Capture).
pub(crate) fn capture_options(recording: &RecordingSettings) -> CaptureOptions {
    let mut options = CaptureOptions::for_rate(frame_rate(recording));
    options.cursor = recording.cursor;
    options
}

/// The replay ring's byte budget for the user's buffer length (module doc, Ring budget).
pub(crate) fn ring_budget(recording: &RecordingSettings, audio: &AudioSettings) -> ByteSize {
    recording.buffer_bytes(audio, recording.replay_buffer)
}

/// The span a ring holds and its byte budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RingPlan {
    pub(crate) span: TimeSpan,
    pub(crate) budget: ByteSize,
}

/// The plan of a run's ring: the user's buffer length, or `hold` when a match report asks for
/// a longer one (module doc, The hold).
pub(crate) fn ring_plan(
    recording: &RecordingSettings,
    audio: &AudioSettings,
    hold: Option<TimeSpan>,
) -> RingPlan {
    let span = hold.map_or(recording.replay_buffer, |hold| hold.max(recording.replay_buffer));
    RingPlan { span, budget: recording.buffer_bytes(audio, span) }
}

/// Free space below this is [`bsp_model::stats::HealthIssue::DiskLow`].
pub(crate) fn disk_low_threshold(ring_budget: ByteSize) -> ByteSize {
    DISK_LOW_FLOOR.max(ByteSize::from_bytes(ring_budget.as_bytes().saturating_mul(2)))
}

/// The recording's video feed in bytes (module doc).
pub(crate) fn video_feed_bytes(recording: &RecordingSettings) -> usize {
    let per_second = u64::from(recording.planned_bitrate().as_bps() / 8);
    let bytes =
        usize::try_from(per_second.saturating_mul(VIDEO_FEED_SECONDS)).unwrap_or(usize::MAX);
    bytes.clamp(VIDEO_FEED_MIN, VIDEO_FEED_MAX)
}

/// The audio tracks to capture for the game process `pid`, in track order: the game's tree
/// always, then each optional track turned on.
pub(crate) fn audio_sources(
    audio: &AudioSettings,
    pid: u32,
) -> Vec<(AudioTrackKind, CaptureSource)> {
    let mut sources = Vec::with_capacity(AudioTrackKind::ALL.len());
    sources.push((AudioTrackKind::Game, CaptureSource::GameTree { pid }));
    if audio.system {
        sources.push((AudioTrackKind::System, CaptureSource::AllButTree { pid }));
    }
    if audio.microphone {
        let device = audio.microphone_device.clone();
        sources.push((AudioTrackKind::Microphone, CaptureSource::Microphone { device }));
    }
    sources
}

/// What a running session does with new effective settings of its game (module doc, Changes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reaction {
    /// Nothing that runs was built from what changed.
    Keep,
    /// The running pipeline takes the change; the ring keeps its packets.
    Live(LiveChange),
    /// The pipeline stops and starts again on the new settings.
    Restart,
}

/// The steps of a live change; each `Some` is one step on the running pipeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveChange {
    /// The encoder's new rate control.
    pub(crate) rate: Option<RateControl>,
    /// The ring's new byte budget and span.
    pub(crate) ring: Option<(ByteSize, TimeSpan)>,
    /// The capture's new cursor switch.
    pub(crate) cursor: Option<bool>,
    /// The encoder's new sharper regions.
    pub(crate) regions: Option<SharpRegions>,
}

/// What a running session does when its game's effective settings go from `old` to `new` (module
/// doc, Changes).
pub(crate) fn reaction(old: &Settings, new: &Settings) -> Reaction {
    match change_class(old, new) {
        None | Some(ChangeClass::NextUse) => Reaction::Keep,
        Some(ChangeClass::Restart) => Reaction::Restart,
        Some(ChangeClass::Live) => {
            let changed = |field: GameField| field.differs(old, new);
            let rate = changed(GameField::RateControl);
            let ring = rate || changed(GameField::ReplayBuffer);
            let recording = &new.recording;
            Reaction::Live(LiveChange {
                rate: rate.then_some(recording.rate_control),
                ring: ring.then(|| (ring_budget(recording, &new.audio), recording.replay_buffer)),
                cursor: changed(GameField::Cursor).then_some(recording.cursor),
                regions: changed(GameField::SharpRegions).then_some(recording.sharp_regions),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::game::GameId;
    use bsp_model::settings::BufferStorage;
    use bsp_model::units::Bitrate;

    use super::*;

    #[test]
    fn budgets_follow_the_bitrate_and_the_buffer_length_with_headroom() {
        let mut settings = Settings::default();
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(80));
        settings.recording.replay_buffer = TimeSpan::from_secs(60);
        settings.audio = AudioSettings {
            system: false,
            microphone: false,
            bitrate: Bitrate::from_kbps(160),
            ..settings.audio
        };
        // 80 Mbit/s and 160 kbit/s over 60 s: 600 MB + 1.2 MB, times 1.25.
        let budget = ring_budget(&settings.recording, &settings.audio);
        assert_eq!(budget, ByteSize::from_bytes(751_500_000));
        assert_eq!(disk_low_threshold(budget), DISK_LOW_FLOOR);
        assert_eq!(disk_low_threshold(ByteSize::from_gib(4)), ByteSize::from_gib(8));
        // 4 s of 80 Mbit/s is 40 MB, inside the feed's bounds.
        assert_eq!(video_feed_bytes(&settings.recording), 40_000_000);
        settings.recording.rate_control = RateControl::Quality(20);
        assert_eq!(video_feed_bytes(&settings.recording), 100_000_000);
    }

    /// The hold is the longer of the two spans, with that span's budget; the user's
    /// budget stays what it was.
    #[test]
    fn a_held_ring_plans_the_longer_span_and_its_budget() {
        let mut settings = Settings::default();
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(80));
        settings.recording.replay_buffer = TimeSpan::from_secs(60);
        settings.audio.bitrate = Bitrate::from_kbps(160);
        (settings.audio.system, settings.audio.microphone) = (false, false);
        let (recording, audio) = (&settings.recording, &settings.audio);
        let owner =
            RingPlan { span: TimeSpan::from_secs(60), budget: ByteSize::from_bytes(751_500_000) };
        assert_eq!(ring_plan(recording, audio, None), owner);
        assert_eq!(ring_budget(recording, audio), owner.budget);
        // 75 min: 75 times the minute's budget.
        let held = ring_plan(recording, audio, Some(TimeSpan::from_secs(75 * 60)));
        assert_eq!(held.span, TimeSpan::from_secs(75 * 60));
        assert_eq!(held.budget, ByteSize::from_bytes(75 * 751_500_000));
        // A hold shorter than the user's buffer changes nothing.
        assert_eq!(ring_plan(recording, audio, Some(TimeSpan::from_secs(30))), owner);
    }

    /// The defaults open the game's tree alone; the other apps and the microphone each
    /// come as their own track only once turned on.
    #[test]
    fn the_defaults_capture_the_game_alone_and_each_optional_track_once_turned_on() {
        let mut audio = Settings::default().audio;
        let game = || (AudioTrackKind::Game, CaptureSource::GameTree { pid: 42 });
        assert_eq!(audio_sources(&audio, 42), [game()]);
        audio.system = true;
        audio.microphone = true;
        let others = (AudioTrackKind::System, CaptureSource::AllButTree { pid: 42 });
        let microphone = (AudioTrackKind::Microphone, CaptureSource::Microphone { device: None });
        assert_eq!(audio_sources(&audio, 42), [game(), others, microphone]);
    }

    /// The settings of a session at 80 Mbit/s with a 60 s buffer and the game's track alone.
    fn running() -> Settings {
        let mut settings = Settings::default();
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(80));
        settings.recording.replay_buffer = TimeSpan::from_secs(60);
        settings.recording.cursor = false;
        settings.audio.system = false;
        settings.audio.microphone = false;
        settings
    }

    #[test]
    fn what_nothing_running_was_built_from_keeps_the_session() {
        let old = running();
        assert_eq!(reaction(&old, &old), Reaction::Keep);
        let mut new = old.clone();
        new.recording.clip_length = TimeSpan::from_secs(15);
        new.recording.short_clip_length = TimeSpan::from_secs(10);
        new.recording.buffer_with_game = !old.recording.buffer_with_game;
        new.audio.microphone_device = Some("a device nothing records from".to_owned());
        new.auto_clips.verdict_labels = !old.auto_clips.verdict_labels;
        assert_eq!(reaction(&old, &new), Reaction::Keep);
    }

    #[test]
    fn a_live_change_names_its_steps_and_the_ring_follows_the_bitrate_and_the_length() {
        let old = running();
        let budget = |settings: &Settings| ring_budget(&settings.recording, &settings.audio);
        let live = |new: &Settings| match reaction(&old, new) {
            Reaction::Live(change) => change,
            other => panic!("{other:?}"),
        };

        let mut slower = old.clone();
        let rate = RateControl::Bitrate(Bitrate::from_mbps(40));
        slower.recording.rate_control = rate;
        let ring = Some((budget(&slower), TimeSpan::from_secs(60)));
        let none = LiveChange::default();
        assert_eq!(live(&slower), LiveChange { rate: Some(rate), ring, ..none });
        assert!(budget(&slower) < budget(&old));

        let mut quality = old.clone();
        quality.recording.rate_control = RateControl::Quality(24);
        assert_eq!(live(&quality).rate, Some(RateControl::Quality(24)));

        let mut longer = old.clone();
        longer.recording.replay_buffer = TimeSpan::from_secs(120);
        let ring = Some((budget(&longer), TimeSpan::from_secs(120)));
        assert_eq!(live(&longer), LiveChange { ring, ..none });

        let mut cursor = old.clone();
        cursor.recording.cursor = true;
        assert_eq!(live(&cursor), LiveChange { cursor: Some(true), ..none });

        // Sharper regions: the encoder's map alone, the ring keeps its budget.
        let mut sharper = old.clone();
        let regions = SharpRegions::from_slice(&[bsp_model::settings::SharpRegion::CENTRE]);
        sharper.recording.sharp_regions = regions;
        assert_eq!(live(&sharper), LiveChange { regions: Some(regions), ..none });

        // All three at once, and a value read at its next use beside them.
        let mut all = slower;
        all.recording.replay_buffer = TimeSpan::from_secs(30);
        all.recording.cursor = true;
        all.recording.clip_length = TimeSpan::from_secs(15);
        let ring = Some((budget(&all), TimeSpan::from_secs(30)));
        let all_steps = LiveChange { rate: Some(rate), ring, cursor: Some(true), regions: None };
        assert_eq!(live(&all), all_steps);
    }

    #[test]
    fn what_the_session_was_built_on_restarts_it_whatever_else_changed() {
        type Change = fn(&mut Settings);
        let old = running();
        let changes: [(&str, Change); 7] = [
            ("frame rate", |s| s.recording.frame_rate = 30),
            ("hdr", |s| s.recording.hdr = !s.recording.hdr),
            ("system audio", |s| s.audio.system = true),
            ("audio bitrate", |s| s.audio.bitrate = Bitrate::from_kbps(96)),
            ("gpu", |s| s.general.gpu = Some(7.into())),
            // The ring is built for its storage.
            ("buffer storage", |s| {
                s.recording.buffer_storage = match s.recording.buffer_storage {
                    BufferStorage::Memory => BufferStorage::Ssd,
                    BufferStorage::Ssd => BufferStorage::Memory,
                };
            }),
            ("a live one beside it", |s| {
                s.recording.frame_rate = 30;
                s.recording.cursor = true;
            }),
        ];
        for (name, change) in changes {
            let mut new = old.clone();
            change(&mut new);
            assert_eq!(reaction(&old, &new), Reaction::Restart, "{name}");
        }
    }

    /// The reaction compares what one game runs on: another game's own values change nothing for
    /// it, and neither do the all-games values it does not follow.
    #[test]
    fn only_the_running_games_effective_settings_count() {
        let (cs2, finals) = (GameId::new("cs2"), GameId::new("the-finals"));
        let mut sent = running();
        let mut own = sent.clone();
        own.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(30));
        sent.per_game.set(&cs2, GameField::RateControl, &own);
        let before = sent.for_game(&cs2);

        let mut other = sent.clone();
        let mut theirs = sent.clone();
        theirs.recording.frame_rate = 30;
        theirs.recording.rate_control = RateControl::Quality(20);
        other.per_game.set(&finals, GameField::FrameRate, &theirs);
        other.per_game.set(&finals, GameField::RateControl, &theirs);
        assert_eq!(reaction(&before, &other.for_game(&cs2)), Reaction::Keep);
        assert_eq!(reaction(&sent.for_game(&finals), &other.for_game(&finals)), Reaction::Restart);

        // The all-games bitrate changes: the game with its own keeps its session.
        let mut all_games = sent.clone();
        all_games.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(50));
        assert_eq!(reaction(&before, &all_games.for_game(&cs2)), Reaction::Keep);
        let live = reaction(&sent.for_game(&finals), &all_games.for_game(&finals));
        assert!(matches!(live, Reaction::Live(LiveChange { rate: Some(_), .. })), "{live:?}");
    }
}
