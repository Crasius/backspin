//! The Games page's words for each game with auto clips (`bsp_model::game` modules `auto_clips` and
//! `integration`): the one step a game asks of the user once its auto clips are on, and its state
//! in a few plain words from the recorder's status (`Notice::Integrations`). The recorder decides
//! the states; this module only words them, so the page never guesses a state the recorder did not
//! report. The words name no method, port, path or number.
//!
//! **Match modes** (a game's `ModeDef`s from its integration crate, CS2's): the modes the page
//! offers a switch for ([`modes`]), and the activity sentence once per match whose mode the user
//! keeps off ([`ModeOffNews`]): a match is the recorder's `SourceState::ModeOff` with its mode key
//! and map, so another map or a match after the menu says it again, and a stretch without payloads
//! (waiting) does not. The words of a mode come from its game's integration
//! (`ModeDef::in_a_match`); a key it does not list reads "this mode".
//!
//! **The badges** ([`badges`]): the facts and a HUD game's needs under the game's banner.
//!
//! **The match report** ([`report`]): the words of the report an integration declares
//! (`bsp_integration::ReportDef`).
//!
//! **The sources** ([`sources`]): how a game's auto clips are made, the same fields for every
//! source of every game: the banner's chips and the list behind its (i), and what a target
//! needs while every source of its kind is off.

pub mod badges;
pub mod report;
pub mod sources;

use std::collections::BTreeMap;

use bsp_model::game::{GameId, GameIntegration, GameProfile, GameSource, ModeDef, SourceState};

/// How a status reads: quiet, live (the accent dot: events arrive now) or a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    Live,
    Problem,
}

/// A game's state in a few words, and how it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub words: String,
    pub tone: Tone,
}

impl Status {
    fn quiet(words: &str) -> Self {
        Self { words: words.to_owned(), tone: Tone::Quiet }
    }

    fn live(words: &str) -> Self {
        Self { words: words.to_owned(), tone: Tone::Live }
    }
}

/// The step `game` asks of the user once its auto clips are on: a launch option its integration
/// needs (Dota 2's); `None` for a game that needs nothing.
pub fn setup(game: &GameProfile) -> Option<String> {
    let option = bsp_games::by_id(&game.id)?.gsi.as_ref()?.launch_option?;
    Some(format!("Add {option} to the Steam launch options, then restart {}.", game.name))
}

/// The state of a game whose auto clips are `on`, from its entry in the recorder's status;
/// `None` while the recorder has not reported the game (the page says once that states show when
/// it runs).
pub fn status(entry: Option<&GameIntegration>, on: bool) -> Option<Status> {
    if !on {
        return Some(Status::quiet("Off"));
    }
    let entry = entry?;
    let Some(headline) = entry.headline() else {
        return Some(Status::quiet("On"));
    };
    Some(state(&entry.game, headline.source, &headline.state))
}

/// One source's state of `game` in words (module doc).
fn state(game: &GameId, source: GameSource, state: &SourceState) -> Status {
    match (state, source) {
        // The settings are on and the recorder has not applied them yet.
        (SourceState::Off, _) => Status::quiet("Off"),
        (SourceState::NotRunning, _) => Status::quiet("Waiting for the game"),
        (SourceState::Waiting, GameSource::LocalApiPush) => {
            Status::quiet("Waiting for the game's events")
        }
        (SourceState::Waiting, GameSource::LocalApiPoll) => Status::quiet("Waiting for a match"),
        (SourceState::Waiting, GameSource::ScreenRules) => Status::quiet("Waiting for the picture"),
        (SourceState::Waiting, GameSource::StatsFiles) => Status::quiet("Looking for the stats"),
        (SourceState::Waiting, GameSource::LogFile) => Status::quiet("Looking for the game's log"),
        (SourceState::Waiting, GameSource::MatchReport) => {
            Status::quiet("Waiting for a match to end")
        }
        (SourceState::Receiving, GameSource::MatchReport) => Status::live("Last match read"),
        (SourceState::Receiving, GameSource::LogFile) => Status::live("Reading the game's log"),
        (SourceState::Receiving, GameSource::ScreenRules) => Status::live("Watching this match"),
        (SourceState::Receiving, GameSource::StatsFiles) => Status::live("Watching your runs"),
        (SourceState::Receiving, _) => Status::live("Connected"),
        (SourceState::ModeOff { mode, .. }, _) => Status {
            words: format!("Connected, no auto clips in {}", in_a_match(game, mode)),
            tone: Tone::Quiet,
        },
        (SourceState::PortInUse { .. }, _) => {
            Status { words: "Blocked by another program".to_owned(), tone: Tone::Problem }
        }
        (SourceState::Problem { reason }, _) => {
            let end = if reason.ends_with('.') { "" } else { "." };
            Status { words: format!("Problem: {reason}{end}"), tone: Tone::Problem }
        }
    }
}

/// The match modes `game` chooses its auto clips by: those of its integration with a switch
/// (`ModeDef::switch`, CS2's seven), none for a game without modes. A mode without a switch
/// stands for a value no switch covers and always makes auto clips.
pub fn modes(game: &GameProfile) -> Vec<&'static ModeDef> {
    bsp_games::by_id(&game.id).map(|game| game.switched_modes().collect()).unwrap_or_default()
}

/// How the mode `key` of `game` reads in a sentence (module doc, Match modes).
fn in_a_match(game: &GameId, key: &str) -> &'static str {
    let mode = bsp_games::by_id(game).and_then(|game| game.mode(key));
    mode.map_or("this mode", |mode| mode.in_a_match)
}

/// The matches whose mode-off sentence the activity log holds (module doc, Match modes).
#[derive(Debug, Default)]
pub struct ModeOffNews {
    said: BTreeMap<GameId, (String, String)>,
}

impl ModeOffNews {
    /// The sentences `list`, the recorder's new status, adds: one per game that entered a match
    /// in a mode kept off since the last list.
    pub fn take(&mut self, list: &[GameIntegration]) -> Vec<String> {
        let mut news = Vec::new();
        for entry in list {
            let state = entry.headline().map(|source| &source.state);
            match state {
                Some(SourceState::ModeOff { mode, map }) => {
                    let current = (mode.clone(), map.clone());
                    if self.said.get(&entry.game) != Some(&current) {
                        let words = in_a_match(&entry.game, mode);
                        news.push(format!("Auto clips are off in {words}."));
                        self.said.insert(entry.game.clone(), current);
                    }
                }
                Some(SourceState::Waiting) => {}
                _ => {
                    self.said.remove(&entry.game);
                }
            }
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::game::SourceStatus;

    use super::*;

    fn game(id: &str) -> GameProfile {
        bsp_games::catalog().by_id(&GameId::new(id)).cloned().unwrap()
    }

    fn entry(source: GameSource, state: SourceState) -> GameIntegration {
        GameIntegration {
            game: GameId::new("cs2"),
            auto_clips: true,
            sources: vec![SourceStatus { source, state, last_event: None }],
        }
    }

    #[test]
    fn only_a_game_with_a_launch_option_asks_a_step() {
        assert_eq!(
            setup(&game("dota-2")).as_deref(),
            Some("Add -gamestateintegration to the Steam launch options, then restart Dota 2.")
        );
        for id in ["cs2", "league-of-legends", "the-finals", "kovaaks", "fortnite"] {
            assert_eq!(setup(&game(id)), None, "{id} asks nothing");
        }
    }

    #[test]
    fn each_state_reads_as_a_few_plain_words() {
        let push = GameSource::LocalApiPush;
        let poll = GameSource::LocalApiPoll;
        let words = |source, state| status(Some(&entry(source, state)), true).unwrap();
        assert_eq!(status(None, false), Some(Status::quiet("Off")), "off needs no recorder");
        assert_eq!(status(None, true), None, "no state is guessed before the recorder tells");
        assert_eq!(words(push, SourceState::NotRunning), Status::quiet("Waiting for the game"));
        assert_eq!(
            words(push, SourceState::Waiting),
            Status::quiet("Waiting for the game's events")
        );
        assert_eq!(words(poll, SourceState::Waiting), Status::quiet("Waiting for a match"));
        let screen = GameSource::ScreenRules;
        assert_eq!(words(screen, SourceState::Waiting), Status::quiet("Waiting for the picture"));
        assert_eq!(words(push, SourceState::Receiving), Status::live("Connected"));
        assert_eq!(words(screen, SourceState::Receiving), Status::live("Watching this match"));
        let stats = GameSource::StatsFiles;
        assert_eq!(words(stats, SourceState::Waiting), Status::quiet("Looking for the stats"));
        assert_eq!(words(stats, SourceState::Receiving), Status::live("Watching your runs"));
        let report = GameSource::MatchReport;
        assert_eq!(
            words(report, SourceState::Waiting),
            Status::quiet("Waiting for a match to end")
        );
        assert_eq!(words(report, SourceState::Receiving), Status::live("Last match read"));
        let blocked = words(push, SourceState::PortInUse { port: 52_317 });
        assert_eq!(blocked.tone, Tone::Problem);
        assert!(!blocked.words.contains("52317"), "no number in the normal view");
        let reason = "Counter-Strike 2 was not found in a Steam library".to_owned();
        assert_eq!(
            words(push, SourceState::Problem { reason }).words,
            "Problem: Counter-Strike 2 was not found in a Steam library."
        );
    }

    #[test]
    fn a_game_offers_the_switched_modes_of_its_integration() {
        let keys = |id| modes(&game(id)).iter().map(|mode| mode.key).collect::<Vec<_>>();
        let cs2 =
            ["competitive", "wingman", "casual", "deathmatch", "arms_race", "retakes", "workshop"];
        assert_eq!(keys("cs2"), cs2, "every mode but the one without a switch");
        assert!(keys("dota-2").is_empty(), "no modes to choose");
        assert_eq!(in_a_match(&GameId::new("cs2"), "workshop"), "a workshop or custom map");
        assert_eq!(in_a_match(&GameId::new("cs2"), "danger_zone"), "this mode", "a later key");
    }

    /// The activity sentence comes once per match: not again while the match runs or its
    /// payloads pause, again for another map or after the menu.
    #[test]
    fn the_mode_off_sentence_comes_once_per_match() {
        let push = GameSource::LocalApiPush;
        let off =
            |map: &str| SourceState::ModeOff { mode: "deathmatch".to_owned(), map: map.to_owned() };
        let mut news = ModeOffNews::default();
        let mut said = |state: SourceState| news.take(&[entry(push, state)]);
        let sentence = vec!["Auto clips are off in Deathmatch.".to_owned()];
        assert_eq!(said(SourceState::Receiving), Vec::<String>::new());
        assert_eq!(said(off("de_mirage")), sentence, "the match starts");
        assert_eq!(said(off("de_mirage")), Vec::<String>::new(), "the same match");
        assert_eq!(said(SourceState::Waiting), Vec::<String>::new(), "a pause");
        assert_eq!(said(off("de_mirage")), Vec::<String>::new(), "still the same match");
        assert_eq!(said(off("de_dust2")), sentence, "the next map");
        assert_eq!(said(SourceState::Receiving), Vec::<String>::new(), "the menu");
        assert_eq!(said(off("de_dust2")), sentence, "a new match after the menu");
        let words = status(Some(&entry(push, off("de_dust2"))), true).unwrap();
        assert_eq!(words, Status::quiet("Connected, no auto clips in Deathmatch"));
    }
}
