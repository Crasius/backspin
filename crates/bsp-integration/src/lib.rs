//! The contract of a game integration: what one game crate (`crates/game-<id>`) hands
//! the app, so a new game plugs in as a crate of its own and one line in `bsp-games`, and nothing
//! else in the workspace names it.
//!
//! - **A game is a constant.** Each game crate exports one [`Game`]: its id, name and
//!   executables, its Steam app (library art, GSI routing), the match modes the user chooses
//!   from ([`ModeDef`]), what its page tells the user about its auto clips
//!   ([`Game::auto_clip_facts`], [`Game::rounds`]), and at most one source of each kind: a push
//!   integration ([`GsiDef`]), a poll integration ([`PollDef`]), stats files ([`StatsDef`]), its
//!   own text log ([`LogDef`]), a match report of its publisher ([`ReportDef`]), screen rules
//!   ([`HudDef`]). A game the app knows only by name is a [`Game`] without sources, listed in
//!   `bsp-games` itself.
//! - **How its clips are made** (module `about`): per source what it delivers and which kinds it
//!   fires ([`Game::about`]), and the HUD elements its screen rules read
//!   ([`Game::hud_elements`]). They sit on the [`Game`], not on each source's definition, so a
//!   source's definition stays the machinery's data alone.
//! - **A game declares its event kinds**: [`Game::events`], one definition
//!   (`bsp_model::event::EventDef`) per kind its sources can emit plus the streak it counts, each
//!   a constant of the game's module `events`. A kind is the game's own; what handles events
//!   reads the definition and names no kind. The `bsp-games` tests hold every game's
//!   declarations to their rules and to what its sources name.
//! - **Machinery stays out.** The listener, the config file writer, the TLS client, the poll
//!   thread, the stats folder watch with its history lookup, the log tail and the HUD detector
//!   are generic and live in `bsp-events` and `bsp-detect`; a game crate brings only data and pure
//!   code: folders, addresses, payload types, trackers, its stats file reader and history
//!   statement, its log's line reader, HUD profiles. A match report's fetch thread and its
//!   file, loopback and HTTPS I/O are machinery too (`bsp_events::report`); the game brings the
//!   steps of one attempt as pure code over that I/O ([`ReportFetch`], module `report`).
//!   It depends on `bsp-model` and this crate only (repo-lint RL005), so it opens no socket, no
//!   file and no thread, and its trackers test with plain fixtures.
//! - **Typed inside, erased outside.** A game implements typed traits ([`GsiTracker`],
//!   [`PollRound`], [`PollTracker`]) over its own payload types; [`GsiTrackerDef::of`] and
//!   [`PollTrackerDef::of`] erase them into the `Dyn*` traits the engine holds, one per game. A
//!   payload crosses threads boxed ([`GsiPayload`], [`PollSnapshot`]) and reaches only the
//!   tracker of its own game. A stats file needs no state of the game's: its reader is a plain
//!   function from a file's name and text to a [`StatsRun`].
//! - **Languages are data.** A HUD game ships one profile per HUD language it supports
//!   ([`HudLanguage`], a folder `hud/<code>/` of its crate); the user's choice picks one
//!   (`IntegrationSettings::language`), the first is the default. What its screen rules
//!   need of the game's own settings, its language and its colour mode, and where the game keeps
//!   them, is data of its crate too ([`HudNeeds`]), so the settings can say whether the
//!   game is set to what they read.

mod about;
mod facts;
mod gsi;
mod hud;
pub mod language;
pub mod log;
mod needs;
mod poll;
mod report;
mod stats_files;

use bsp_model::event::{self, EventDef};
use bsp_model::game::{GameId, GameProfile, GameSource, ModeDef};

pub use about::{ElementRole, HudElement, HudPart, SourceAbout};
pub use facts::{Fact, FactKind};
pub use gsi::{DynGsiTracker, GsiDef, GsiPayload, GsiTracker, GsiTrackerDef, MatchInfo};
pub use hud::{HudDef, HudLanguage};
pub use log::{
    DynLogTracker, LogDef, LogFact, LogMatch, LogQuery, LogRoot, LogTracker, LogTrackerDef,
};
pub use needs::{ColourMode, ColourNeed, HudNeeds, Setting, SettingFile};
pub use poll::{
    DynPollRound, DynPollTracker, LoopbackGet, PollDef, PollRound, PollSnapshot, PollTracker,
    PollTrackerDef, RoundError,
};
pub use report::{
    Answer, HeaderValue, MatchMoment, MatchReport, ReportAnchor, ReportDef, ReportError,
    ReportEvent, ReportFetch, ReportFetchDef, ReportIo, ReportRoot, Secret,
};
pub use stats_files::{HistoryDef, HistoryValue, StatsDef, StatsError, StatsRoot, StatsRun};

/// One game the app knows (module doc, A game is a constant).
#[derive(Debug)]
pub struct Game {
    /// The stable slug (`GameId`): clips subfolder, settings key, crate name `game-<id>`.
    pub id: &'static str,
    /// The real name shown everywhere.
    pub name: &'static str,
    /// Executable file names, compared without case.
    pub executables: &'static [&'static str],
    /// The Steam app: the key of its art in Steam's library cache and, for a push integration,
    /// the `provider.appid` of its payloads. `None` for a game Steam does not sell.
    pub steam_app_id: Option<u32>,
    /// The match modes the user chooses for auto clips, in the order the settings list them;
    /// empty when the game has none to choose.
    pub modes: &'static [ModeDef],
    /// Whether its source reports the rounds of a match ([`GsiTracker::round_state`]): a round
    /// is then one clip and its Multi-kill target goes by the tiers, where every other game's
    /// goes by the least kills of a fight (`bsp_model::settings::auto_clips`). The game's
    /// page shows the condition this names; the policy itself follows what the source reports.
    pub rounds: bool,
    /// The kinds it declares whose event ends a round (CS2's round and match won): the split of
    /// a recording that kept no round states cuts at them (`bsp_policy::split`, Rounds).
    /// Empty for a game without such a kind.
    pub round_ends: &'static [&'static str],
    /// What the user should know before relying on its auto clips, as short facts its page
    /// shows as badges under the banner ([`Fact`]): a mode they do not work in (Battlefield 6's
    /// REDSEC). Empty for a game with nothing to say.
    pub auto_clip_facts: &'static [Fact],
    /// What each of its sources delivers (module `about`): one per source, none for a game
    /// without sources.
    pub about: &'static [SourceAbout],
    /// The HUD elements its screen rules read (module `about`); empty without screen rules.
    pub hud_elements: &'static [HudElement],
    /// The event kinds it declares (crate doc), in the order its page lists their targets;
    /// empty for a game without sources, which makes no auto clips.
    pub events: &'static [&'static EventDef],
    pub gsi: Option<GsiDef>,
    pub poll: Option<PollDef>,
    pub stats: Option<StatsDef>,
    pub log: Option<LogDef>,
    pub report: Option<ReportDef>,
    pub hud: Option<HudDef>,
}

impl Game {
    /// A game known by name only: recorded, clipped by hotkey, no auto clips.
    pub const fn listed(
        id: &'static str,
        name: &'static str,
        executables: &'static [&'static str],
        steam_app_id: Option<u32>,
    ) -> Self {
        Self {
            id,
            name,
            executables,
            steam_app_id,
            modes: &[],
            rounds: false,
            round_ends: &[],
            auto_clip_facts: &[],
            about: &[],
            hud_elements: &[],
            events: &[],
            gsi: None,
            poll: None,
            stats: None,
            log: None,
            report: None,
            hud: None,
        }
    }

    pub fn game_id(&self) -> GameId {
        GameId::new(self.id)
    }

    /// Its sources, push before poll before log before the match report before stats files
    /// before screen rules.
    pub fn sources(&self) -> Vec<GameSource> {
        let push = self.gsi.as_ref().map(|_| GameSource::LocalApiPush);
        let poll = self.poll.as_ref().map(|_| GameSource::LocalApiPoll);
        let log = self.log.as_ref().map(|_| GameSource::LogFile);
        let report = self.report.as_ref().map(|_| GameSource::MatchReport);
        let stats = self.stats.as_ref().map(|_| GameSource::StatsFiles);
        let screen = self.hud.as_ref().map(|_| GameSource::ScreenRules);
        [push, poll, log, report, stats, screen].into_iter().flatten().collect()
    }

    /// The catalog's entry of the game (`GameCatalog`).
    pub fn profile(&self) -> GameProfile {
        GameProfile {
            id: self.game_id(),
            name: self.name.to_owned(),
            executables: self.executables.iter().map(|exe| (*exe).to_owned()).collect(),
            sources: self.sources(),
        }
    }

    /// The mode of `key` among its modes.
    pub fn mode(&self, key: &str) -> Option<&'static ModeDef> {
        ModeDef::find(self.modes, key)
    }

    /// What its source `source` delivers (module `about`).
    pub fn about_of(&self, source: GameSource) -> Option<&'static SourceAbout> {
        self.about.iter().find(|about| about.source == source)
    }

    /// The kind of `id` among the kinds it declares.
    pub fn event(&self, id: &str) -> Option<&'static EventDef> {
        event::find(self.events, id)
    }

    /// The modes the settings show a switch for.
    pub fn switched_modes(&self) -> impl Iterator<Item = &'static ModeDef> {
        self.modes.iter().filter(|mode| mode.switch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listed_game_has_no_sources_and_its_profile_carries_its_executables() {
        const GAME: Game = Game::listed("deadlock", "Deadlock", &["deadlock.exe"], Some(1_422_450));
        let profile = GAME.profile();
        assert_eq!(profile.id, GameId::new("deadlock"));
        assert_eq!(profile.name, "Deadlock");
        assert!(profile.matches_executable("DEADLOCK.EXE"));
        assert_eq!(profile.sources, []);
        assert_eq!(GAME.mode("competitive"), None);
        assert_eq!((GAME.events.len(), GAME.event("kill")), (0, None));
        assert_eq!((GAME.rounds, GAME.auto_clip_facts), (false, &[][..]));
        assert_eq!((GAME.about, GAME.hud_elements), (&[][..], &[][..]));
        assert_eq!(GAME.about_of(GameSource::ScreenRules), None);
    }
}
