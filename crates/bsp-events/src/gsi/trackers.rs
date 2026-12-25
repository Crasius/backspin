//! One tracker per push game, made from its integration (`bsp_integration::GsiTrackerDef`) and fed
//! only its own game's payloads. The engine holds one [`GsiTrackers`] for the recorder's life and
//! feeds it every payload the listener accepts, also while no session of the payload's game runs,
//! so each tracker's baseline stays current; the engine routes the events only to a session of
//! the payload's game.
//!
//! **The match gate** ([`GsiTrackers::gate`]): whether the match a tracker follows lets its
//! events become auto clips with the user's settings. A game with modes to choose
//! (`bsp_integration::Game::modes`) opens only in the modes the user allows
//! (`IntegrationSettings::auto_clips_in`) and stays shut before its tracker knows a match; a game
//! without modes is always open. The trackers emit their events either way, so their baselines
//! stay current; the engine drops what the gate shuts.

use std::vec::Drain;

use bsp_integration::{DynGsiTracker, Game, GsiPayload, MatchInfo};
use bsp_model::clip::FacetKind;
use bsp_model::event::Event;
use bsp_model::game::{GameId, ModeDef};
use bsp_model::settings::IntegrationSettings;
use bsp_model::time::Timestamp;

/// What the match gate lets through (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchGate {
    /// The events may become auto clips.
    Open,
    /// No match is known yet: no auto clip.
    NoMatch,
    /// The match runs in a mode the user keeps off.
    ModeOff(&'static ModeDef),
}

/// The tracker of each push game (module doc).
#[derive(Debug)]
pub struct GsiTrackers {
    trackers: Vec<(&'static Game, Box<dyn DynGsiTracker>)>,
    events: Vec<Event>,
}

impl GsiTrackers {
    /// A tracker with no baseline for each of `games` that pushes.
    pub fn new(games: impl IntoIterator<Item = &'static Game>) -> Self {
        let trackers = games
            .into_iter()
            .filter_map(|game| game.gsi.as_ref().map(|gsi| (game, gsi.tracker.make())))
            .collect();
        Self { trackers, events: Vec::new() }
    }

    /// The events `payload`, received at `now`, adds to what its game's tracker has seen.
    pub fn feed(&mut self, payload: &GsiPayload, now: Timestamp) -> Drain<'_, Event> {
        self.events.clear();
        let events = &mut self.events;
        if let Some((_, tracker)) =
            self.trackers.iter_mut().find(|(game, _)| is(game, payload.game()))
        {
            tracker.feed(payload, now, &mut |event| events.push(event));
        }
        self.events.drain(..)
    }

    /// The match the tracker of `game` follows; `None` before a match and for a tracker that
    /// follows none (module doc, The match gate).
    pub fn match_of(&self, game: &GameId) -> Option<MatchInfo<'_>> {
        self.tracker(game).and_then(|(_, tracker)| tracker.current_match())
    }

    /// The fact of `kind` that the tracker of `game` states of the match it follows
    /// (`bsp_integration::GsiTracker::facet`).
    pub fn facet_of(&self, game: &GameId, kind: FacetKind) -> Option<&str> {
        self.tracker(game).and_then(|(_, tracker)| tracker.facet(kind))
    }

    /// Whether the match of `game`'s tracker lets its events become auto clips with `settings`
    /// (module doc, The match gate).
    pub fn gate(&self, game: &GameId, settings: &IntegrationSettings) -> MatchGate {
        let Some((integration, tracker)) = self.tracker(game) else { return MatchGate::Open };
        if integration.modes.is_empty() {
            return MatchGate::Open;
        }
        match tracker.current_match() {
            None => MatchGate::NoMatch,
            Some(seen) if settings.auto_clips_in(game, seen.mode) => MatchGate::Open,
            Some(seen) => MatchGate::ModeOff(seen.mode),
        }
    }

    fn tracker(&self, game: &GameId) -> Option<(&'static Game, &dyn DynGsiTracker)> {
        let (integration, tracker) = self.trackers.iter().find(|(g, _)| is(g, game))?;
        Some((*integration, tracker.as_ref()))
    }
}

fn is(game: &Game, id: &GameId) -> bool {
    game.id == id.as_str()
}

#[cfg(test)]
mod tests {
    use std::vec::Drain;

    use bsp_i18n::Text;
    use bsp_integration::{GsiDef, GsiTracker, GsiTrackerDef};
    use bsp_model::event::{BOOKMARK, EventDef, EventSource};
    use serde::Deserialize;

    use super::*;

    /// The test game's one kind.
    static KILL: EventDef = EventDef { id: "kill", ..BOOKMARK };

    static MODES: [ModeDef; 3] = [
        ModeDef {
            key: "ranked",
            label: Text::plain("Ranked"),
            in_a_match: Text::plain("Ranked"),
            on_by_default: true,
            switch: true,
        },
        ModeDef {
            key: "fun",
            label: Text::plain("Fun"),
            in_a_match: Text::plain("Fun"),
            on_by_default: false,
            switch: true,
        },
        ModeDef {
            key: "other",
            label: Text::plain("Other modes"),
            in_a_match: Text::plain("this mode"),
            on_by_default: true,
            switch: false,
        },
    ];

    /// `mode` names one of [`MODES`] by key; no `mode` is no match.
    #[derive(Deserialize)]
    struct Payload {
        mode: Option<String>,
    }

    /// Emits a kill per payload and follows the payload's mode.
    #[derive(Debug, Default)]
    struct Tracker {
        mode: Option<&'static ModeDef>,
        out: Vec<Event>,
    }

    impl GsiTracker for Tracker {
        type Payload = Payload;

        fn feed(&mut self, payload: &Payload, at: Timestamp) -> Drain<'_, Event> {
            self.mode = payload.mode.as_deref().and_then(|key| ModeDef::find(&MODES, key));
            self.out.push(Event::new(&KILL, at, EventSource::GameApi));
            self.out.drain(..)
        }

        fn current_match(&self) -> Option<MatchInfo<'_>> {
            self.mode.map(|mode| MatchInfo { mode, mode_value: mode.key, map: "arena" })
        }

        fn facet(&self, kind: FacetKind) -> Option<&str> {
            self.mode.map(|mode| mode.label.source()).filter(|_| kind == FacetKind::Mode)
        }
    }

    const fn game(id: &'static str, modes: &'static [ModeDef]) -> Game {
        Game {
            modes,
            gsi: Some(GsiDef {
                install_dir: id,
                config_dir: &["cfg"],
                config_dir_may_be_missing: false,
                launch_option: None,
                components: &["provider"],
                tracker: GsiTrackerDef::of::<Tracker>(),
            }),
            ..Game::listed(id, id, &[], Some(1))
        }
    }

    static MODAL: Game = game("modal", &MODES);
    static PLAIN: Game = game("plain", &[]);
    static LISTED: Game = Game::listed("listed", "Listed", &[], None);

    fn payload(game: &Game, mode: Option<&str>) -> GsiPayload {
        let body = mode.map_or_else(|| "{}".to_owned(), |mode| format!(r#"{{"mode":"{mode}"}}"#));
        let gsi = game.gsi.as_ref().unwrap();
        gsi.tracker.parse(game.game_id(), body.as_bytes()).unwrap()
    }

    /// The gate's table: each mode with the default settings, a mode turned on, the mode without
    /// a switch, no match yet, and a game without modes.
    #[test]
    fn the_gate_opens_only_in_the_modes_the_owner_allows_and_never_before_a_match() {
        let modal = MODAL.game_id();
        let defaults = IntegrationSettings::default();
        let mut fun_on = IntegrationSettings::default();
        fun_on.set_auto_clips_in(&modal, &MODES[1], true);
        let at = Timestamp::from_hns(1);
        let rows = [
            ("ranked", &defaults, MatchGate::Open),
            ("fun", &defaults, MatchGate::ModeOff(&MODES[1])),
            ("fun", &fun_on, MatchGate::Open),
            ("other", &defaults, MatchGate::Open),
        ];
        for (mode, settings, expected) in rows {
            let mut trackers = GsiTrackers::new([&MODAL, &PLAIN, &LISTED]);
            assert_eq!(trackers.gate(&modal, settings), MatchGate::NoMatch, "no match yet");
            assert_eq!(trackers.feed(&payload(&MODAL, Some(mode)), at).count(), 1);
            assert_eq!(trackers.gate(&modal, settings), expected, "{mode}");
            assert_eq!(trackers.match_of(&modal).map(|seen| seen.mode.key), Some(mode));
        }
        let mut trackers = GsiTrackers::new([&MODAL, &PLAIN, &LISTED]);
        trackers.feed(&payload(&MODAL, Some("fun")), at).for_each(drop);
        trackers.feed(&payload(&MODAL, None), at).for_each(drop);
        assert_eq!(trackers.gate(&modal, &defaults), MatchGate::NoMatch, "the menu");
        assert_eq!(trackers.gate(&PLAIN.game_id(), &defaults), MatchGate::Open, "no modes");
        assert_eq!(trackers.match_of(&PLAIN.game_id()), None);
    }

    /// A payload feeds only its own game's tracker, and a game that does not push has none.
    #[test]
    fn a_payload_feeds_its_own_games_tracker_only() {
        let mut trackers = GsiTrackers::new([&MODAL, &PLAIN, &LISTED]);
        let at = Timestamp::from_hns(1);
        assert_eq!(trackers.feed(&payload(&PLAIN, Some("ranked")), at).count(), 1);
        assert_eq!(trackers.match_of(&MODAL.game_id()), None, "the other game's tracker");
        assert_eq!(trackers.facet_of(&MODAL.game_id(), FacetKind::Mode), None);
        assert_eq!(trackers.facet_of(&PLAIN.game_id(), FacetKind::Mode), Some("Ranked"));
        assert_eq!(trackers.facet_of(&LISTED.game_id(), FacetKind::Mode), None, "no tracker");
        assert_eq!(trackers.match_of(&PLAIN.game_id()).map(|m| m.mode.key), Some("ranked"));
        let mut only_plain = GsiTrackers::new([&PLAIN]);
        assert_eq!(only_plain.feed(&payload(&MODAL, Some("ranked")), at).count(), 0);
    }
}
