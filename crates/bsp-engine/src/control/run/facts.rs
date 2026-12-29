//! The facts of a run's match (`super::Run::facts`): what a source states of the match its game
//! plays, kept for the run and read by the control modules that clip it. Today the game's log
//! states them (`super::super::log_tail`); the facts name no source, so any source that knows
//! the match may state them.
//!
//! - **The mode gate** ([`MatchFacts::admitted`]). Unstated, the gate is open: a game whose
//!   sources state no match clips by its events alone. Once a source states matches, an event
//!   of the run passes only inside a match whose mode the user allows
//!   (`IntegrationSettings::auto_clips_in`), so a detector's kill in the menus or in a mode kept
//!   off makes no clip and is not stored (`super::super::clips`, Match modes). The gate reads the
//!   settings when it is asked, so a switch turned during a match counts at once. A source that
//!   stops reading unstates it, and the events pass by themselves again. CS2's push integration
//!   keeps its own gate in `crate::gsi`, since its payload's round state is dropped with it.
//! - **Rounds.** A round's end is kept with the game's round number ([`MatchFacts::round_ends`],
//!   at most [`ROUND_ENDS`], our own bound, the oldest dropped). The start of the next round may
//!   be stated for a time still to come ([`MatchFacts::next_round`]); the trigger policy gets it
//!   once an event or the clock passes that time, and it is dropped when the match ends or is
//!   left first.
//! - **A finished match's facts stay** until the next match starts, for the match report
//!   (`report`: the game's query, set when its source hands one over), its mode with them
//!   ([`MatchFacts::match_admitted`]): the query comes after the player left the match, when the
//!   gate no longer names it, so the report asks the mode of the match it is about.
//! - **Times** are the engine's: each fact's own time, mapped from the line or payload that
//!   stated it, never its arrival.

use bsp_integration::LogQuery;
use bsp_model::game::{GameId, ModeDef};
use bsp_model::settings::IntegrationSettings;
use bsp_model::time::Timestamp;

/// The round ends kept per match (module doc, Rounds).
pub(in crate::control) const ROUND_ENDS: usize = 64;

/// Whether a source states the run's matches, and where the player is (module doc, The mode
/// gate).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Gate {
    #[default]
    Unstated,
    /// Stated: no match runs.
    Menus,
    /// Stated: the player is in a match of this mode.
    Match(&'static ModeDef),
}

/// The facts of a run's match (module doc).
#[derive(Debug, Default)]
pub(in crate::control) struct MatchFacts {
    /// The match as its source names it; `None` before a line named it.
    pub(in crate::control) key: Option<String>,
    pub(in crate::control) started: Option<Timestamp>,
    pub(in crate::control) ended: Option<Timestamp>,
    /// By the game's round number, oldest first (module doc, Rounds).
    pub(in crate::control) round_ends: Vec<(u32, Timestamp)>,
    /// The game's query for the match's report, once its source handed it over.
    pub(in crate::control) report: Option<LogQuery>,
    /// The next round's start, while its time has not come (module doc, Rounds).
    pub(in crate::control) next_round: Option<Timestamp>,
    /// The match's map, for the status of a mode kept off.
    pub(in crate::control) map: Option<String>,
    /// The mode of the match these facts are of, kept after it ended (module doc, A finished
    /// match's facts stay).
    played: Option<&'static ModeDef>,
    gate: Gate,
    /// The log said that the match's mode makes no auto clips.
    off_said: bool,
}

impl MatchFacts {
    /// A source states the run's matches from now on; none runs yet.
    pub(in crate::control) fn stated(&mut self) {
        if self.gate == Gate::Unstated {
            self.gate = Gate::Menus;
        }
    }

    /// No source states them any more: the gate opens (module doc, The mode gate).
    pub(in crate::control) fn unstated(&mut self) {
        self.gate = Gate::Unstated;
        self.next_round = None;
    }

    /// The player is in the match that started at `started` in `mode`, on `map`, named `key`
    /// once known; true when it is a new match, whose earlier facts are gone.
    pub(in crate::control) fn entered(
        &mut self,
        started: Timestamp,
        mode: &'static ModeDef,
        key: Option<&str>,
        map: Option<&str>,
    ) -> bool {
        let new = self.started != Some(started);
        if new {
            *self = Self { started: Some(started), ..Self::default() };
        }
        self.gate = Gate::Match(mode);
        self.played = Some(mode);
        if let Some(key) = key {
            self.key = Some(key.to_owned());
        }
        self.map = map.map(str::to_owned);
        new
    }

    /// The player left the match for the menus.
    pub(in crate::control) fn left(&mut self) {
        self.gate = Gate::Menus;
        self.next_round = None;
    }

    /// The match ended at `at`.
    pub(in crate::control) fn match_ended(&mut self, at: Timestamp) {
        self.ended = Some(at);
        self.next_round = None;
    }

    /// Round `round` ended at `at` (module doc, Rounds).
    pub(in crate::control) fn round_ended(&mut self, round: u32, at: Timestamp) {
        if self.round_ends.len() >= ROUND_ENDS {
            self.round_ends.remove(0);
        }
        self.round_ends.push((round, at));
    }

    /// The mode of the match the player is in, while a source states it.
    pub(in crate::control) fn mode(&self) -> Option<&'static ModeDef> {
        match self.gate {
            Gate::Match(mode) => Some(mode),
            Gate::Unstated | Gate::Menus => None,
        }
    }

    /// Whether an event of `game`'s run may become an auto clip with `settings` now (module
    /// doc, The mode gate).
    pub(in crate::control) fn admitted(
        &self,
        game: &GameId,
        settings: &IntegrationSettings,
    ) -> bool {
        match self.gate {
            Gate::Unstated => true,
            Gate::Menus => false,
            Gate::Match(mode) => settings.auto_clips_in(game, mode),
        }
    }

    /// Whether the match these facts are of, running or ended, may make auto clips of `game`
    /// with `settings` now: by its own mode, never by the gate of a later moment (module doc, A
    /// finished match's facts stay). No match stated, none.
    pub(in crate::control) fn match_admitted(
        &self,
        game: &GameId,
        settings: &IntegrationSettings,
    ) -> bool {
        self.played.is_some_and(|mode| settings.auto_clips_in(game, mode))
    }

    /// The mode kept off, the first time it is asked for in this match: for the one log line.
    pub(in crate::control) fn say_off(
        &mut self,
        game: &GameId,
        settings: &IntegrationSettings,
    ) -> Option<&'static ModeDef> {
        let mode = self.mode().filter(|mode| !settings.auto_clips_in(game, mode))?;
        (!std::mem::replace(&mut self.off_said, true)).then_some(mode)
    }
}

#[cfg(test)]
mod tests {
    use bsp_i18n::Text;
    use bsp_model::time::TimeSpan;

    use super::*;

    static ON: ModeDef = ModeDef {
        key: "on",
        label: Text::plain("On"),
        in_a_match: Text::plain("On"),
        on_by_default: true,
        switch: true,
    };
    static OFF: ModeDef = ModeDef {
        key: "off",
        label: Text::plain("Off"),
        in_a_match: Text::plain("Off"),
        on_by_default: false,
        switch: true,
    };

    fn at(secs: i64) -> Timestamp {
        Timestamp::default() + TimeSpan::from_secs(secs)
    }

    #[test]
    fn the_gate_is_open_unstated_shut_in_the_menus_and_follows_the_mode() {
        let (game, settings) = (GameId::new("test"), IntegrationSettings::default());
        let mut facts = MatchFacts::default();
        assert!(facts.admitted(&game, &settings), "no source states matches");
        facts.stated();
        assert!(!facts.admitted(&game, &settings), "the menus");
        assert!(facts.entered(at(10), &OFF, None, Some("dust")));
        assert!(!facts.admitted(&game, &settings), "a mode kept off");
        assert_eq!(facts.say_off(&game, &settings).map(|m| m.key), Some("off"));
        assert_eq!(facts.say_off(&game, &settings), None, "said once per match");
        let mut on = settings.clone();
        on.set_auto_clips_in(&game, &OFF, true);
        assert!(facts.admitted(&game, &on), "the switch counts at once");
        assert!(!facts.entered(at(10), &OFF, Some("key"), Some("dust")), "the same match");
        assert_eq!(facts.key.as_deref(), Some("key"));
        facts.left();
        assert!(!facts.admitted(&game, &on));
        facts.unstated();
        assert!(facts.admitted(&game, &settings), "the source stopped");
        facts.stated();
        assert!(facts.entered(at(20), &ON, None, None) && facts.admitted(&game, &settings));
    }

    #[test]
    fn a_new_match_drops_the_old_ones_facts_and_round_ends_are_bounded() {
        let mut facts = MatchFacts::default();
        facts.entered(at(0), &ON, Some("first"), None);
        for round in 0..70 {
            facts.round_ended(round, at(i64::from(round)));
        }
        assert_eq!(facts.round_ends.len(), ROUND_ENDS);
        assert_eq!(facts.round_ends.first(), Some(&(6, at(6))), "the oldest dropped");
        facts.next_round = Some(at(100));
        facts.match_ended(at(90));
        assert_eq!((facts.ended, facts.next_round), (Some(at(90)), None));
        facts.report = Some(LogQuery::new(&1_u8));
        facts.left();
        assert!(facts.report.is_some() && facts.key.is_some(), "kept until the next match");
        let (game, settings) = (GameId::new("test"), IntegrationSettings::default());
        assert!(!facts.admitted(&game, &settings), "the menus' gate");
        assert!(facts.match_admitted(&game, &settings), "the ended match's own mode");
        facts.entered(at(200), &OFF, None, None);
        assert!(!facts.match_admitted(&game, &settings), "the next match's mode");
        let cleared =
            (facts.key.is_none(), facts.ended, facts.round_ends.len(), facts.report.is_none());
        assert_eq!(cleared, (true, None, 0, true));
    }
}
