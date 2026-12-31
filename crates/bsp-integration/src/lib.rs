//! The contract of a game integration: what one game crate (`crates/game-<id>`) hands
//! the app, so a new game plugs in as a crate of its own and one line in `bsp-games`, and nothing
//! else in the workspace names it.
//!
//! - **A game is data and code.** A [`Game`] says everything the app and the recorder must know of
//!   it: its id, name and
//!   executables, its Steam app (library art, GSI routing), the match modes the user chooses
//!   from ([`ModeDef`]), what its page tells the user about its auto clips
//!   ([`Game::auto_clip_facts`], [`Game::rounds`]), and at most one source of each kind: a push
//!   integration ([`GsiDef`]), a poll integration ([`PollDef`]), stats files ([`StatsDef`]), its
//!   own text log ([`LogDef`]), a match report of its publisher ([`ReportDef`]), screen rules
//!   ([`HudDef`]). All of it is plain data: a game crate declares it as a constant, its add-on
//!   writes it into the package ([`Game::to_json`]), and the recorder and the app read it there
//!   ([`Game::read`]) without linking the crate. What data cannot say, the parsers and trackers,
//!   is its [`Code`], which runs in the game's add-on and answers one question at a time
//!   ([`GameAsk`], module `code`).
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
//!   [`PollTrackerDef::of`] erase them into the `Dyn*` traits a game that runs is held by. A stats file
//!   needs no state of the game's: its reader is a plain function from a file's name and text to
//!   a [`StatsRun`].
//! - **Languages are data.** A HUD game ships one profile per HUD language it supports
//!   ([`HudLanguage`], a folder `game/hud/<code>/` of its package); the user's choice picks one
//!   (`IntegrationSettings::language`), the first is the default. What its screen rules
//!   need of the game's own settings, its language and its colour mode, and where the game keeps
//!   them, is data of its crate too ([`HudNeeds`]), so the settings can say whether the
//!   game is set to what they read.

mod about;
mod code;
mod description;
mod facts;
mod gsi;
mod hud;
pub mod language;
pub mod log;
mod needs;
mod poll;
mod report;
mod stats_files;

bsp_i18n::catalog!("en", "de", "es");

use bsp_i18n::{Catalog, Text};
use bsp_model::event::{self, EventDef};
use bsp_model::game::{GameId, GameProfile, GameSource, ModeDef};
use bsp_model::kept::{self, Str};
use serde::{Deserialize, Serialize};

pub use about::{ElementRole, HudElement, HudPart, SourceAbout};
pub use code::memory::Memory;
pub use code::{
    Code, GameAnswer, GameAsk, GameCode, LogLine, LogSaid, Native, Reach, Reached, Said, SaidEvent,
    SaidMatch, answer,
};
pub use description::{Description, FORMAT};
pub use facts::{Fact, FactKind};
pub use gsi::{DynGsiTracker, GsiDef, GsiPayload, GsiTracker, GsiTrackerDef, MatchInfo};
pub use hud::{HudDef, HudLanguage};
pub use log::{
    DynLogTracker, LogDef, LogFact, LogMatch, LogQuery, LogRoot, LogTracker, LogTrackerDef,
};
pub use needs::{ColourMode, ColourNeed, HudNeeds, Setting, SettingFile, SettingRead};
pub use poll::{
    DynPollRound, DynPollTracker, LoopbackGet, PollDef, PollMemory, PollRound, PollSnapshot,
    PollTracker, PollTrackerDef, RoundError,
};
pub use report::{
    Answer, HeaderValue, MatchMoment, MatchReport, ReportAnchor, ReportDef, ReportError,
    ReportEvent, ReportFetch, ReportFetchDef, ReportIo, ReportRoot, Secret,
};
pub use stats_files::{
    HistoryDef, HistoryValue, StatsDef, StatsError, StatsReader, StatsRoot, StatsRun,
};

/// One game the app knows (crate doc, A game is data and code).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Game {
    /// Its words in every language it brings. They stand before all that names one of them.
    pub words: &'static Catalog,
    /// The stable slug (`GameId`): clips subfolder, settings key, crate name `game-<id>`.
    #[serde(deserialize_with = "kept::text")]
    pub id: Str,
    /// The real name shown everywhere.
    #[serde(deserialize_with = "kept::text")]
    pub name: Str,
    /// Executable file names, compared without case.
    #[serde(deserialize_with = "kept::texts")]
    pub executables: &'static [Str],
    /// The Steam app: the key of its art in Steam's library cache and, for a push integration,
    /// the `provider.appid` of its payloads. `None` for a game Steam does not sell.
    #[serde(default)]
    pub steam_app_id: Option<u32>,
    /// Whose the pictures `game/header.jpg` and `game/hero.jpg` of its package are, in the words
    /// their rights' owner asks for; `None` for a game that installs only through Steam, whose
    /// client keeps its pictures.
    #[serde(default)]
    pub art_credit: Option<Text>,
    /// The match modes the user chooses for auto clips, in the order the settings list them;
    /// empty when the game has none to choose.
    #[serde(default, deserialize_with = "kept::list")]
    pub modes: &'static [ModeDef],
    /// Whether its source reports the rounds of a match ([`GsiTracker::round_state`]): a round
    /// is then one clip and its Multi-kill target goes by the tiers, where every other game's
    /// goes by the least kills of a fight (`bsp_model::settings::auto_clips`). The game's
    /// page shows the condition this names; the policy itself follows what the source reports.
    #[serde(default)]
    pub rounds: bool,
    /// The kinds it declares whose event ends a round (CS2's round and match won): the split of
    /// a recording that kept no round states cuts at them (`bsp_policy::split`, Rounds).
    /// Empty for a game without such a kind.
    #[serde(default, deserialize_with = "kept::texts")]
    pub round_ends: &'static [Str],
    /// What the user should know before relying on its auto clips, as short facts its page
    /// shows as badges under the banner ([`Fact`]): a mode they do not work in (Battlefield 6's
    /// REDSEC). Empty for a game with nothing to say.
    #[serde(default, deserialize_with = "kept::list")]
    pub auto_clip_facts: &'static [Fact],
    /// What each of its sources delivers (module `about`): one per source, none for a game
    /// without sources.
    #[serde(default, deserialize_with = "kept::list")]
    pub about: &'static [SourceAbout],
    /// The HUD elements its screen rules read (module `about`); empty without screen rules.
    #[serde(default, deserialize_with = "kept::list")]
    pub hud_elements: &'static [HudElement],
    /// The event kinds it declares (crate doc), in the order its page lists their targets;
    /// empty for a game without sources, which makes no auto clips.
    #[serde(default, deserialize_with = "kept::each")]
    pub events: &'static [&'static EventDef],
    #[serde(default)]
    pub gsi: Option<GsiDef>,
    #[serde(default)]
    pub poll: Option<PollDef>,
    #[serde(default)]
    pub stats: Option<StatsDef>,
    #[serde(default)]
    pub log: Option<LogDef>,
    #[serde(default)]
    pub report: Option<ReportDef>,
    #[serde(default)]
    pub hud: Option<HudDef>,
    /// What only its crate has (module `code`): never part of its data.
    #[serde(skip)]
    pub code: Code,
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
            words: Catalog::EMPTY,
            id,
            name,
            executables,
            steam_app_id,
            art_credit: None,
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
            code: Code::NONE,
        }
    }

    /// Its facts as JSON: what its package says of it.
    #[expect(clippy::wrong_self_convention, reason = "a game is copied nowhere")]
    pub fn to_json(&self) -> serde_json::Result<String> {
        #[derive(Serialize)]
        struct Written<'a> {
            format: u32,
            #[serde(flatten)]
            game: &'a Game,
        }
        serde_json::to_string(&Written { format: FORMAT, game: self })
    }

    /// The game a package says, `is_ours` when that came with Backspin; an error when anything is
    /// wrong with it ([`Description::problems`]). `files` gives every file of a folder below the
    /// package's `game/` by its name: the HUD profiles, one folder per language. What is read holds
    /// for the rest of the process ([`bsp_model::kept`]).
    pub fn read(
        json: &str,
        is_ours: bool,
        mut files: impl FnMut(&str) -> std::io::Result<Vec<(String, Vec<u8>)>>,
    ) -> std::io::Result<&'static Self> {
        let problems = Description::read(json).map(|own| own.problems(is_ours));
        if let Some(problem) = problems.map_err(std::io::Error::other)?.into_iter().next() {
            return Err(std::io::Error::other(problem));
        }
        let mut game: Self = serde_json::from_str(json)?;
        if let Some(hud) = &mut game.hud {
            let mut languages = hud.languages.to_vec();
            for language in &mut languages {
                let read = files(&format!("hud/{}", language.code))?;
                let keep = |(name, bytes): (String, Vec<u8>)| -> (Str, &'static [u8]) {
                    (Box::leak(name.into_boxed_str()), Vec::leak(bytes))
                };
                language.files = Vec::leak(read.into_iter().map(keep).collect());
            }
            hud.languages = Vec::leak(languages);
        }
        Ok(Box::leak(Box::new(game)))
    }

    /// The game without its integration: known by name, its hotkey clips and recordings work.
    /// What a game is while the user has its add-on switched off.
    #[must_use]
    pub const fn by_name_only(&self) -> Self {
        let named = Self::listed(self.id, self.name, self.executables, self.steam_app_id);
        Self { words: self.words, art_credit: self.art_credit, ..named }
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
    use bsp_i18n::text;
    use bsp_model::event::BOOKMARK;

    use super::*;

    static WIN: EventDef = EventDef { id: "win", ..BOOKMARK };

    const GAME: Game = Game {
        words: &WORDS,
        art_credit: Some(text!("poll.silent")),
        events: &[&WIN],
        round_ends: &["win"],
        hud: Some(HudDef {
            languages: &[HudLanguage::of("en")],
            needs: HudNeeds { language: None, colours: ColourNeed::Any },
        }),
        ..Game::listed("test", "Test", &["Test.exe"], Some(7))
    };

    /// What a package says is the game as its crate declares it, with its words and the files
    /// of its HUD languages.
    #[test]
    fn a_game_reads_back_as_it_was_written_with_its_words_and_files() {
        let json = GAME.to_json().unwrap();
        let files = |folder: &str| {
            assert_eq!(folder, "hud/en");
            Ok(vec![("profile.json".to_owned(), b"{}".to_vec())])
        };
        let read = Game::read(&json, true, files).unwrap();
        assert_eq!(read.to_json().unwrap(), json);
        assert_eq!(read.art_credit.unwrap().get(), GAME.art_credit.unwrap().get());
        assert_eq!(read.event("win").map(|def| def.id), Some("win"));
        assert_eq!(read.hud.unwrap().languages[0].files, [("profile.json", &b"{}"[..])]);

        let missing = |_: &str| Err(std::io::ErrorKind::NotFound.into());
        assert!(
            Game::read(&json, true, missing).is_err(),
            "a HUD game without its profiles is none"
        );
        let named = read.by_name_only();
        assert!(named.sources().is_empty() && named.executables == GAME.executables);
    }
}
