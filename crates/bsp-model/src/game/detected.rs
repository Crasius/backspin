//! Games without a profile: the ones the recorder found on its own, a process in
//! a game store's install folder or a program whose process the evidence proved a game
//! ([`Discovery::Evidence`]), and the ones the user added by their program file
//! ([`Discovery::Added`]). The watcher (`bsp-capture`,
//! discovery) finds them, the engine remembers each one and the recorder keeps the list in
//! `games.json` (`bsp-store`), as its only writer. A detected game records like a catalog game
//! without event sources (`super::source`): the replay buffer, manual clips, bookmarks and long
//! recordings. Auto clips need a source; a detected game starts with none, and its record gains
//! a `sources` field once the user can connect one.
//!
//! - **Identity.** A store game is its folder: a later sighting under a folder of the same name,
//!   compared without case, is the same game whatever its executable, so the many `Game.exe` of
//!   one engine in different folders stay apart. A game found by evidence and a game the user
//!   added are their executable file name; an added game is that wherever it lies, a store
//!   folder included, so it records windowed or in full screen, wherever it is installed.
//! - **Ids** ([`GameId::for_detected`](super::GameId::for_detected)): from the folder name, for
//!   evidence from the executable stem without its engine suffix, for an added game from its
//!   name, with the case kept so the clips folder reads like the game (`FPSAimTrainer`). An id
//!   that another game of the catalog holds, compared without case (Windows folder names ignore
//!   case), gets a suffix.
//! - **Names** ([`DetectedGame::name_from`]): a store game's folder; a game found by evidence by
//!   its window title; an added game's version resource (product name, else file description),
//!   else its folder, else its file stem. Free text is trimmed and cut to
//!   [`DetectedGame::NAME_CHARS`].
//! - **No list of programs.** Whether a program is a game is decided by what it does
//!   (`bsp-capture`, evidence), never by its name.
//! - **Checks and strikes** ([`DetectedGame::judged`], [`DetectedGame::misses`], [`strike`]). A
//!   found game (store or evidence) passes a check at each start before it records: the start
//!   check once the whole rule judged it, the whole rule while not (a `store` entry of a version
//!   1 file). A process of it that ended without passing, although a check ran to its end in
//!   front, is one strike; [`STRIKES`] strikes remove the entry (its clips stay), a pass clears
//!   them. A game the user added is never checked and never struck.
//! - **Record switch.** `record: false` keeps the game in the list but out of the catalog's
//!   recorded games, so the watcher skips it from then on. The user sets it in the recorder's
//!   tray while the game runs ("Don't record `<name>`", "Record `<name>`"), and adding a
//!   switched-off game's program file sets it again; the recorder holds the authoritative value.
//! - **Merging.** The engine folds each new session's sighting in ([`remember_sighting`]: a new
//!   executable joins, `last_seen` moves) and the recorder's list when it arrives
//!   ([`merge_remembered`]: its switch, name, discovery and first sighting win). The recorder
//!   takes the engine's records back with its own switch kept, and for a game the user added
//!   also its name and discovery ([`take_update`]): a sighting the engine made before the add
//!   reached it never turns the user's game into a found one. Each says whether something
//!   changed, so `games.json` is written only then, never per scan.

use serde::{Deserialize, Serialize};

use super::{GameId, GameProfile};
use crate::time::WallTime;

/// The game stores whose install folders the watcher reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameStore {
    Steam,
    Epic,
    Gog,
    Xbox,
    Riot,
    Ubisoft,
    Ea,
}

impl GameStore {
    pub const ALL: [Self; 7] =
        [Self::Steam, Self::Epic, Self::Gog, Self::Xbox, Self::Riot, Self::Ubisoft, Self::Ea];

    /// Where the game was found, as the settings list it.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam library",
            Self::Epic => "Epic library",
            Self::Gog => "GOG library",
            Self::Xbox => "Xbox library",
            Self::Riot => "Riot Games library",
            Self::Ubisoft => "Ubisoft library",
            Self::Ea => "EA library",
        }
    }
}

/// How a game that has no profile came into the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Discovery {
    /// Its executable lies in the store's install folder.
    Store(GameStore),
    /// Its process passed the evidence's rule (`bsp-capture`); version 1 files call it
    /// `full_screen`.
    #[serde(alias = "full_screen")]
    Evidence,
    /// The user added it by its program file (module doc, Identity).
    Added,
}

impl Discovery {
    /// How the settings name it ("Steam library", "Detected", "Added by you").
    pub const fn label(self) -> &'static str {
        match self {
            Self::Store(store) => store.label(),
            Self::Evidence => "Detected",
            Self::Added => "Added by you",
        }
    }
}

/// The strikes that remove a found game (module doc, Checks and strikes; our own number).
pub const STRIKES: u8 = 3;

/// What [`strike`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Strike {
    /// The game holds one more strike; its record as it is now.
    Counted(DetectedGame),
    /// The game reached [`STRIKES`] and left the list; its last record.
    Removed(DetectedGame),
}

impl Strike {
    /// The record either way, its strikes counted.
    pub const fn game(&self) -> &DetectedGame {
        match self {
            Self::Counted(game) | Self::Removed(game) => game,
        }
    }
}

/// What the watcher saw of a game without a profile, for the engine to remember.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detection {
    /// The name shown everywhere: the store folder's, a remembered game's, or the window title.
    pub name: String,
    pub found: Discovery,
    /// The executable file name the game runs as.
    pub executable: String,
}

/// A detected game as the recorder remembers it (`games.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedGame {
    pub id: GameId,
    pub name: String,
    pub found: Discovery,
    /// Executable file names, compared without case.
    pub executables: Vec<String>,
    pub first_seen: WallTime,
    /// The start of its last session.
    pub last_seen: WallTime,
    /// The user records it (module doc, Record switch).
    #[serde(default = "recorded")]
    pub record: bool,
    /// The whole rule passed once; the start check is enough from then on (module doc, Checks
    /// and strikes).
    #[serde(default)]
    pub judged: bool,
    /// Sessions in a row that ended without a pass although a check ran to its end in front.
    #[serde(default)]
    pub misses: u8,
}

const fn recorded() -> bool {
    true
}

impl DetectedGame {
    /// The longest name a free text gives (our own number: a tray menu line).
    pub const NAME_CHARS: usize = 64;

    /// The record of a game the user added by its program file `executable` at `now`: recorded,
    /// and seen first and last at the moment it was added, until it runs.
    pub fn added(id: GameId, name: String, executable: String, now: WallTime) -> Self {
        Self {
            id,
            name,
            found: Discovery::Added,
            executables: vec![executable],
            first_seen: now,
            last_seen: now,
            record: true,
            judged: true,
            misses: 0,
        }
    }

    /// A game's name from a free text (a window title, a version resource): trimmed, every run
    /// of whitespace and control characters as one space, at most [`Self::NAME_CHARS`]
    /// characters; `None` when nothing is left.
    pub fn name_from(text: &str) -> Option<String> {
        let mut name = String::with_capacity(text.len().min(Self::NAME_CHARS * 4));
        for word in text.split(|c: char| c.is_whitespace() || c.is_control()) {
            if word.is_empty() {
                continue;
            }
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(word);
        }
        if name.is_empty() {
            return None;
        }
        match name.char_indices().nth(Self::NAME_CHARS) {
            Some((cut, _)) => name.get(..cut).map(|kept| kept.trim_end().to_owned()),
            None => Some(name),
        }
    }

    /// The game as the catalog lists it: manual clips and recordings, no event sources.
    pub fn profile(&self) -> GameProfile {
        GameProfile {
            id: self.id.clone(),
            name: self.name.clone(),
            executables: self.executables.clone(),
            sources: Vec::new(),
        }
    }

    pub fn matches_executable(&self, exe_name: &str) -> bool {
        self.executables.iter().any(|e| e.eq_ignore_ascii_case(exe_name))
    }

    fn add_executable(&mut self, exe_name: &str) {
        if !exe_name.is_empty() && !self.matches_executable(exe_name) {
            self.executables.push(exe_name.to_owned());
        }
    }
}

/// Folds a sighting of game `id` at the start of a session at `now` into `games`: a new game is
/// added and recorded, a known one gains the executable and its `last_seen`. A sighting is a
/// pass (module doc, Checks and strikes): the game counts as judged and its strikes clear. The
/// record as it is now when something changed.
pub fn remember_sighting(
    games: &mut Vec<DetectedGame>,
    id: &GameId,
    detection: &Detection,
    now: WallTime,
) -> Option<DetectedGame> {
    let Some(game) = games.iter_mut().find(|game| &game.id == id) else {
        let game = DetectedGame {
            id: id.clone(),
            name: detection.name.clone(),
            found: detection.found,
            executables: vec![detection.executable.clone()],
            first_seen: now,
            last_seen: now,
            record: true,
            judged: true,
            misses: 0,
        };
        games.push(game.clone());
        return Some(game);
    };
    let before = game.clone();
    game.add_executable(&detection.executable);
    game.last_seen = game.last_seen.max(now);
    game.judged = true;
    game.misses = 0;
    (*game != before).then(|| game.clone())
}

/// One strike for the found game `id` (module doc, Checks and strikes); `None` for a game the
/// list does not hold and for one the user added.
pub fn strike(games: &mut Vec<DetectedGame>, id: &GameId) -> Option<Strike> {
    let at = games.iter().position(|game| &game.id == id && game.found != Discovery::Added)?;
    let game = games.get_mut(at)?;
    game.misses = game.misses.saturating_add(1);
    if game.misses < STRIKES {
        return Some(Strike::Counted(game.clone()));
    }
    Some(Strike::Removed(games.remove(at)))
}

/// Folds the recorder's list into `games`: a game it alone knows is added; for one both know,
/// its Record switch, name, discovery, first sighting, check and strikes win, the executables
/// join and the later `last_seen` stays. The merged records that differ from the recorder's
/// copy, which the recorder must learn.
pub fn merge_remembered(
    games: &mut Vec<DetectedGame>,
    remembered: &[DetectedGame],
) -> Vec<DetectedGame> {
    let mut news = Vec::new();
    for copy in remembered {
        let Some(game) = games.iter_mut().find(|game| game.id == copy.id) else {
            games.push(copy.clone());
            continue;
        };
        game.record = copy.record;
        game.name.clone_from(&copy.name);
        game.found = copy.found;
        game.judged = copy.judged;
        game.misses = copy.misses;
        game.first_seen = game.first_seen.min(copy.first_seen);
        game.last_seen = game.last_seen.max(copy.last_seen);
        let mut executables = copy.executables.clone();
        for exe in &game.executables {
            if !executables.iter().any(|known| known.eq_ignore_ascii_case(exe)) {
                executables.push(exe.clone());
            }
        }
        game.executables = executables;
        if game != copy {
            news.push(game.clone());
        }
    }
    news
}

/// The recorder takes the engine's `update` into its list: a new game is added; a known one is
/// replaced, its Record switch kept (the recorder's value is the user's), and for a game the
/// user added also its name and discovery (module doc, Merging); a found game that reached
/// [`STRIKES`] leaves the list (module doc, Checks and strikes). True when the list changed.
pub fn take_update(games: &mut Vec<DetectedGame>, update: &DetectedGame) -> bool {
    if update.misses >= STRIKES && update.found != Discovery::Added {
        let before = games.len();
        games.retain(|game| game.id != update.id);
        return games.len() != before;
    }
    let Some(game) = games.iter_mut().find(|game| game.id == update.id) else {
        games.push(update.clone());
        return true;
    };
    let mut next = DetectedGame { record: game.record, ..update.clone() };
    if game.found == Discovery::Added {
        next.found = Discovery::Added;
        next.name.clone_from(&game.name);
    }
    let changed = *game != next;
    *game = next;
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> WallTime {
        WallTime::from_unix_millis(ms)
    }

    fn seen(name: &str, exe: &str) -> Detection {
        Detection {
            name: name.to_owned(),
            found: Discovery::Store(GameStore::Steam),
            executable: exe.to_owned(),
        }
    }

    #[test]
    fn a_sighting_adds_a_game_then_only_new_executables_and_later_sessions_change_it() {
        let mut games = Vec::new();
        let id = GameId::new("FPSAimTrainer");
        let first = remember_sighting(&mut games, &id, &seen("FPSAimTrainer", "Aim.exe"), at(10));
        let first = first.expect("a new game");
        assert!(first.record);
        assert_eq!((first.first_seen, first.last_seen), (at(10), at(10)));
        assert_eq!(remember_sighting(&mut games, &id, &seen("x", "AIM.EXE"), at(10)), None);
        let later =
            remember_sighting(&mut games, &id, &seen("x", "Aim-Win64.exe"), at(20)).unwrap();
        assert_eq!(later.executables, ["Aim.exe", "Aim-Win64.exe"]);
        assert_eq!(
            (later.name.as_str(), later.first_seen, later.last_seen),
            ("FPSAimTrainer", at(10), at(20))
        );
        assert_eq!(games.len(), 1);
    }

    #[test]
    fn the_recorders_list_brings_its_switch_and_learns_only_what_the_engine_saw_first() {
        let id = GameId::new("Hades");
        let file = DetectedGame {
            id: id.clone(),
            name: "Hades".to_owned(),
            found: Discovery::Store(GameStore::Epic),
            executables: vec!["Hades.exe".to_owned()],
            first_seen: at(5),
            last_seen: at(8),
            record: false,
            judged: true,
            misses: 1,
        };
        // Before the list arrived, the engine saw the game again with another executable.
        let mut games = Vec::new();
        remember_sighting(&mut games, &id, &seen("Hades", "Hades_dx12.exe"), at(30));
        let news = merge_remembered(&mut games, std::slice::from_ref(&file));
        let merged = games.first().unwrap();
        assert!(!merged.record, "the user's switch wins");
        assert_eq!(merged.misses, 1, "and the recorder's strikes");
        assert_eq!((merged.first_seen, merged.last_seen), (at(5), at(30)));
        assert_eq!(merged.executables, ["Hades.exe", "Hades_dx12.exe"]);
        assert_eq!(news, std::slice::from_ref(merged), "the recorder learns the merge");
        // The same list again changes nothing the recorder does not know.
        let copy = merged.clone();
        assert_eq!(merge_remembered(&mut games, &[copy]), []);
        // A list with a game the engine never saw adds it quietly.
        let other = DetectedGame { id: GameId::new("Other"), ..file };
        assert_eq!(merge_remembered(&mut games, &[other]), []);
        assert_eq!(games.len(), 2);
    }

    #[test]
    fn the_recorder_keeps_its_own_switch_when_it_takes_an_update() {
        let mut mirror = Vec::new();
        let id = GameId::new("Hades");
        let mut games = Vec::new();
        let update =
            remember_sighting(&mut games, &id, &seen("Hades", "Hades.exe"), at(1)).unwrap();
        assert!(take_update(&mut mirror, &update));
        assert!(!take_update(&mut mirror, &update), "no change, no write");
        mirror.first_mut().unwrap().record = false;
        let later = remember_sighting(&mut games, &id, &seen("Hades", "Hades.exe"), at(9)).unwrap();
        assert!(later.record, "the engine had not heard of the switch yet");
        assert!(take_update(&mut mirror, &later));
        let kept = mirror.first().unwrap();
        assert_eq!((kept.record, kept.last_seen), (false, at(9)));
    }

    #[test]
    fn the_file_format_reads_back_and_a_missing_switch_records() {
        let game = DetectedGame {
            id: GameId::new("FPSAimTrainer"),
            name: "FPSAimTrainer".to_owned(),
            found: Discovery::Store(GameStore::Steam),
            executables: vec!["FPSAimTrainer-Win64-Shipping.exe".to_owned()],
            first_seen: at(1),
            last_seen: at(2),
            record: false,
            judged: false,
            misses: 2,
        };
        let json = serde_json::to_string(&game).unwrap();
        assert!(json.contains(r#""found":{"store":"steam"}"#), "{json}");
        assert_eq!(serde_json::from_str::<DetectedGame>(&json).unwrap(), game);
        // A version 1 record: `full_screen` reads as evidence, unchecked and without strikes,
        // and is written as `evidence`.
        let full_screen = r#"{"id":"Game","name":"A Game","found":"full_screen","executables":["Game.exe"],"first_seen":1,"last_seen":2}"#;
        let read: DetectedGame = serde_json::from_str(full_screen).unwrap();
        assert_eq!(
            (read.found, read.record, read.judged, read.misses),
            (Discovery::Evidence, true, false, 0)
        );
        let json = serde_json::to_string(&read).unwrap();
        assert!(json.contains(r#""found":"evidence""#), "{json}");
        assert_eq!(Discovery::Evidence.label(), "Detected");
        assert_eq!(Discovery::Store(GameStore::Gog).label(), "GOG library");
        let added = DetectedGame::added(
            GameId::new("Hades-II"),
            "Hades II".to_owned(),
            "Hades2.exe".into(),
            at(3),
        );
        let json = serde_json::to_string(&added).unwrap();
        assert!(json.contains(r#""found":"added""#), "{json}");
        assert_eq!(serde_json::from_str::<DetectedGame>(&json).unwrap(), added);
        assert_eq!(added.found.label(), "Added by you");
    }

    #[test]
    fn an_added_game_keeps_the_owners_name_and_discovery_through_both_merges() {
        let id = GameId::new("Hollow-Knight");
        let exe = "hollow_knight.exe";
        let added = DetectedGame::added(id.clone(), "Hollow Knight".to_owned(), exe.into(), at(5));
        assert_eq!((added.record, added.first_seen, added.last_seen), (true, at(5), at(5)));
        // The engine saw the game in full screen under the same id before the add reached it.
        let mut engine = Vec::new();
        let title = Detection {
            name: "Hollow Knight - Menu".to_owned(),
            found: Discovery::Evidence,
            executable: exe.to_owned(),
        };
        let seen = remember_sighting(&mut engine, &id, &title, at(9)).unwrap();
        // The recorder takes that sighting: the game stays the user's, and learns the session.
        let mut mirror = vec![added];
        assert!(take_update(&mut mirror, &seen));
        let kept = mirror.first().unwrap();
        assert_eq!(
            (kept.found, kept.name.as_str(), kept.last_seen),
            (Discovery::Added, "Hollow Knight", at(9))
        );
        // The engine takes the recorder's list: the user's game wins there as well.
        assert_eq!(merge_remembered(&mut engine, &mirror), []);
        assert_eq!(engine, mirror);
    }

    /// Three sessions that missed remove a found game, a pass between clears the strikes, and a
    /// game the user added is never struck; the recorder takes the removal from the record.
    #[test]
    fn three_missed_sessions_remove_a_found_game_and_a_pass_clears_its_strikes() {
        let id = GameId::new("T3-Code");
        let found = Detection {
            name: "T3 Code".to_owned(),
            found: Discovery::Evidence,
            executable: "T3 Code (Beta).exe".to_owned(),
        };
        let mut games = Vec::new();
        remember_sighting(&mut games, &id, &found, at(1));
        let mut mirror = games.clone();
        let first = strike(&mut games, &id).unwrap();
        assert_eq!(first.game().misses, 1);
        assert!(matches!(first, Strike::Counted(_)));
        // A pass in between clears the strike: a sighting is one.
        let passed = remember_sighting(&mut games, &id, &found, at(1)).unwrap();
        assert_eq!(passed.misses, 0);
        for misses in 1..STRIKES {
            let counted = strike(&mut games, &id).unwrap();
            assert_eq!(counted, Strike::Counted(DetectedGame { misses, ..passed.clone() }));
            assert!(take_update(&mut mirror, counted.game()));
        }
        let removed = strike(&mut games, &id).unwrap();
        assert!(matches!(&removed, Strike::Removed(game) if game.misses == STRIKES));
        assert_eq!(games, []);
        assert!(take_update(&mut mirror, removed.game()), "the recorder drops it too");
        assert_eq!(mirror, []);
        assert!(!take_update(&mut mirror, removed.game()), "once");
        let mut added = vec![DetectedGame::added(id.clone(), "T3".into(), "t3.exe".into(), at(1))];
        assert_eq!(strike(&mut added, &id), None, "an added game is never struck");
        assert_eq!(strike(&mut added, &GameId::new("Other")), None);
    }

    #[test]
    fn free_text_names_are_trimmed_joined_and_cut() {
        let name = DetectedGame::name_from("  Hollow\tKnight\n ");
        assert_eq!(name.as_deref(), Some("Hollow Knight"));
        assert_eq!(DetectedGame::name_from("\u{7}  "), None);
        let long = "Ä".repeat(DetectedGame::NAME_CHARS + 10);
        let cut = DetectedGame::name_from(&long).map(|name| name.chars().count());
        assert_eq!(cut, Some(DetectedGame::NAME_CHARS));
    }
}
