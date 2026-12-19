//! The words of a game's match report (`bsp_integration::ReportDef`): the row of its switch, what
//! the switch does, and what holding a whole match costs.
//!
//! - **The words name no game.** The provider comes from the game (`ReportDef::provider`).
//! - **What the switch does** depends on the game's other sources: a game that also clips live
//!   (VALORANT's kill feed) takes its clips from the report after each match instead, and live
//!   again with the switch off; a game with the report alone has no auto clips without it.
//! - **The disk line says the engine's number.** With the replay buffer on the SSD the recorder
//!   keeps the whole match while the game runs, the longer of the report's match length and the
//!   user's buffer length; its bytes are `RecordingSettings::buffer_bytes` for the settings the
//!   game runs on, the arithmetic the engine's ring is budgeted with, rounded up to whole gigabytes
//!   (a number and its unit stay on one line). With the buffer in memory nothing more is kept, and
//!   the line says what that means for the clips.
//! - **A game without a report has no words**, so its page has no row.

use bsp_integration::ReportDef;
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::settings::{AudioSettings, BufferStorage, RecordingSettings, Settings};

use crate::logic::lists;

const GB: u64 = 1_000_000_000;

/// What a game's page says of its match report (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportWords {
    /// The switch's row: "Match data from Riot".
    pub row: String,
    /// What the switch does.
    pub hint: String,
    /// What holding the match costs, or what the buffer in memory leaves.
    pub disk: String,
}

/// The match report `game` declares.
pub fn def(game: &GameId) -> Option<&'static ReportDef> {
    #[cfg(test)]
    {
        if let Some(def) = test_game::report_of(game) {
            return Some(def);
        }
    }
    bsp_games::by_id(game)?.report.as_ref()
}

/// The words of the match report of `game` on the settings it runs on; `None` for a game
/// without one.
pub fn words(game: &GameProfile, settings: &Settings) -> Option<ReportWords> {
    let def = def(&game.id)?;
    let runs_on = settings.for_game(&game.id);
    let live = game.sources.iter().any(|source| *source != GameSource::MatchReport);
    Some(words_of(def, live, &runs_on.recording, &runs_on.audio))
}

/// The words of `def` for a game that `live` also clips during a match (module doc, What the
/// switch does).
fn words_of(
    def: &ReportDef,
    live: bool,
    recording: &RecordingSettings,
    audio: &AudioSettings,
) -> ReportWords {
    let provider = def.provider;
    let disk = match recording.buffer_storage {
        BufferStorage::Ssd => {
            let span = def.holds.max(recording.replay_buffer);
            let gb = recording.buffer_bytes(audio, span).as_bytes().div_ceil(GB);
            let min = span.as_millis().max(0) / 60_000;
            format!("Holds the match on the SSD: up to {gb}\u{a0}GB for {min}\u{a0}min.")
        }
        BufferStorage::Memory => {
            let length = lists::span_words(recording.replay_buffer);
            format!("Buffer in memory: only its last {length} can become clips.")
        }
    };
    ReportWords {
        row: format!("Match data from {provider}"),
        hint: format!(
            "On: clips come from {provider} after each match, through your {provider} client. \
             Off: {}.",
            if live { "clips come live" } else { "no auto clips" }
        ),
        disk,
    }
}

/// A match report of a provider of the test's own for a registered game in the page's tests:
/// the page reads the registry, where only VALORANT's report (Riot's) is shipped.
#[cfg(test)]
pub(crate) mod test_game {
    use std::cell::Cell;

    use bsp_integration::{
        MatchReport, ReportDef, ReportError, ReportFetch, ReportFetchDef, ReportIo,
    };
    use bsp_model::game::GameId;
    use bsp_model::time::TimeSpan;

    thread_local! {
        static GAME: Cell<Option<&'static str>> = const { Cell::new(None) };
    }

    struct Nothing;

    impl ReportFetch for Nothing {
        type Query = ();

        fn fetch(_io: &mut dyn ReportIo, (): &()) -> Result<MatchReport, ReportError> {
            Err(ReportError::NotYet)
        }
    }

    /// The report of the provider "Acme", whose matches last up to 75 min.
    pub(crate) static ACME: ReportDef = ReportDef {
        provider: "Acme",
        hosts: &["data.acme.example"],
        loopback_root: None,
        on_by_default: true,
        holds: TimeSpan::from_secs(75 * 60),
        anchor_lag: TimeSpan::ZERO,
        fetch: ReportFetchDef::of::<Nothing>(),
    };

    /// Gives the registered game `id` the report [`ACME`] on this thread until the guard goes.
    pub(crate) fn with_report(id: &'static str) -> impl Drop {
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                GAME.set(None);
            }
        }
        GAME.set(Some(id));
        Guard
    }

    pub(super) fn report_of(game: &GameId) -> Option<&'static ReportDef> {
        GAME.get().filter(|id| *id == game.as_str()).map(|_| &ACME)
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::{GameField, RateControl};
    use bsp_model::time::TimeSpan;
    use bsp_model::units::Bitrate;

    use super::*;

    fn cs2() -> GameProfile {
        bsp_games::catalog().by_id(&GameId::new("cs2")).cloned().unwrap()
    }

    #[test]
    fn a_game_without_a_report_has_no_words_and_one_with_it_names_its_provider() {
        let settings = Settings::default();
        assert_eq!(words(&cs2(), &settings), None, "CS2 has no report");
        let _report = test_game::with_report("cs2");
        let words = words(&cs2(), &settings).expect("the test's report");
        assert_eq!(words.row, "Match data from Acme");
        assert_eq!(
            words.hint,
            "On: clips come from Acme after each match, through your Acme client. Off: clips come \
             live.",
            "CS2 sends its events live too"
        );
        let (recording, audio) = (&settings.recording, &settings.audio);
        let alone = words_of(&test_game::ACME, false, recording, audio);
        assert!(alone.hint.ends_with("Off: no auto clips."), "{}", alone.hint);
    }

    /// The disk line's number is the budget the engine's ring gets for the held span
    /// (`bsp-engine`, `config::ring_plan`, which calls the same `buffer_bytes`).
    #[test]
    fn the_disk_line_names_the_rings_own_budget_for_the_match_and_memory_its_own_length() {
        let mut settings = Settings::default();
        settings.recording.buffer_storage = BufferStorage::Ssd;
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(40));
        settings.recording.replay_buffer = TimeSpan::from_secs(120);
        let (recording, audio) = (&settings.recording, &settings.audio);
        let held = TimeSpan::from_secs(75 * 60);
        let budget = recording.buffer_bytes(audio, held).as_bytes();
        let gb = budget.div_ceil(GB);
        assert!((28..=30).contains(&gb), "40 Mbit/s over 75 min with headroom: {gb} GB");
        let line = words_of(&test_game::ACME, false, recording, audio).disk;
        assert_eq!(
            line,
            format!("Holds the match on the SSD: up to {gb}\u{a0}GB for 75\u{a0}min.")
        );

        // A user's buffer longer than the match is what the ring keeps.
        settings.recording.replay_buffer = TimeSpan::from_secs(90 * 60);
        let (recording, audio) = (&settings.recording, &settings.audio);
        let longer = recording.buffer_bytes(audio, TimeSpan::from_secs(90 * 60)).as_bytes();
        let line = words_of(&test_game::ACME, false, recording, audio).disk;
        assert!(
            line.contains(&format!("up to {}\u{a0}GB for 90\u{a0}min", longer.div_ceil(GB))),
            "{line}"
        );

        settings.recording.buffer_storage = BufferStorage::Memory;
        settings.recording.replay_buffer = TimeSpan::from_secs(120);
        let line = words_of(&test_game::ACME, false, &settings.recording, &settings.audio);
        assert_eq!(line.disk, "Buffer in memory: only its last 2 minutes can become clips.");
    }

    /// A game's own recording values are the ones its ring runs on.
    #[test]
    fn the_disk_line_follows_the_games_own_recording_settings() {
        let _report = test_game::with_report("cs2");
        let mut settings = Settings::default();
        settings.recording.buffer_storage = BufferStorage::Ssd;
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(40));
        let all = words(&cs2(), &settings).unwrap().disk;
        let mut from = settings.clone();
        from.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(80));
        settings.per_game.set(&cs2().id, GameField::RateControl, &from);
        let theirs = words(&cs2(), &settings).unwrap().disk;
        assert_ne!(all, theirs, "twice the bitrate, twice the bytes");
    }
}
