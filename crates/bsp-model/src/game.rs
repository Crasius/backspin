//! Games: which executable is which game, how its events reach us (`source`), its
//! one "Auto clips" switch (`auto_clips`), the match modes a game offers for it (`mode`) and
//! what its sources do right now (`integration`). The games with an integration and the other
//! games the app knows by name come from `bsp-games`, each integration from a crate of its own;
//! this module holds only what every game shares. The recorder finds every other game
//! by its store folder or its full-screen window and remembers it (`detected`).
//! Detection reads only process image paths, window rectangles and window titles (rule
//! `anticheat`, AC-02).

mod auto_clips;
mod detected;
mod integration;
mod mode;
mod source;

use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use auto_clips::{auto_clips_on, disable_auto_clips, enable_auto_clips};
pub use detected::{
    DetectedGame, Detection, Discovery, GameStore, STRIKES, Strike, merge_remembered,
    remember_sighting, strike, take_update,
};
pub use integration::{GameIntegration, SourceState, SourceStatus};
pub use mode::ModeDef;
pub use source::GameSource;

/// A game's stable slug (`cs2`, `the-finals`): the clips subfolder, the key of per-game settings
/// and the name of its integration crate (`crates/game-<id>`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GameId(Arc<str>);

impl GameId {
    pub fn new(slug: &str) -> Self {
        Self(Arc::from(slug))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The id of a detected game (module `detected`, Ids): `base` with its case kept and every
    /// run of characters outside `A-Za-z0-9` as one `-`, `game` when nothing is left; while
    /// `taken` says another game holds it, the first free `-2`, `-3`, ... is appended.
    pub fn for_detected(base: &str, taken: impl Fn(&str) -> bool) -> Self {
        let mut slug = String::with_capacity(base.len());
        for c in base.chars() {
            if c.is_ascii_alphanumeric() {
                slug.push(c);
            } else if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
        }
        let slug = match slug.trim_end_matches('-') {
            "" => "game",
            trimmed => trimmed,
        };
        if !taken(slug) {
            return Self::new(slug);
        }
        let free = (2..=u32::MAX).map(|n| format!("{slug}-{n}")).find(|id| !taken(id));
        free.map_or_else(|| Self::new(slug), |id| Self::new(&id))
    }
}

/// One game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameProfile {
    pub id: GameId,
    /// The real name shown everywhere (never the executable, rule `ui`).
    pub name: String,
    /// Executable file names, compared without case.
    pub executables: Vec<String>,
    /// Where its auto-clip events come from; none for manual clips and recordings only.
    #[serde(default)]
    pub sources: Vec<GameSource>,
}

impl GameProfile {
    pub fn matches_executable(&self, exe_name: &str) -> bool {
        self.executables.iter().any(|e| e.eq_ignore_ascii_case(exe_name))
    }

    pub fn has_source(&self, source: GameSource) -> bool {
        self.sources.contains(&source)
    }
}

/// The games the recorder records: the listed ones (`bsp_games::catalog`, every game the app
/// knows by name) and the detected games the user records ([`GameCatalog::with_detected`]). The
/// listed games come first, so an executable of a listed game never resolves to a detected one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameCatalog {
    games: Vec<GameProfile>,
    /// How many of `games` are listed; the recorded detected games follow.
    listed: usize,
    /// Every remembered detected game, recorded or not.
    detected: Vec<DetectedGame>,
}

impl GameCatalog {
    /// A catalog that lists `games`, without detected ones; the app's is `bsp_games::catalog`.
    pub fn new(games: Vec<GameProfile>) -> Self {
        Self { listed: games.len(), games, detected: Vec::new() }
    }

    /// The catalog with `detected` as its detected games, in place of any before. The ones the
    /// user records join the games without sources; one whose id a listed game holds
    /// stays out of them (the listed game wins) but stays in [`Self::detected`].
    #[must_use]
    pub fn with_detected(mut self, detected: &[DetectedGame]) -> Self {
        self.games.truncate(self.listed);
        detected.clone_into(&mut self.detected);
        for game in detected.iter().filter(|game| game.record) {
            let listed = self.games.iter().take(self.listed).any(|g| g.id == game.id);
            if !listed {
                self.games.push(game.profile());
            }
        }
        self
    }

    /// The games the recorder records, listed ones first.
    pub fn games(&self) -> &[GameProfile] {
        &self.games
    }

    /// The recorded game an executable belongs to, a listed one first.
    pub fn by_executable(&self, exe_name: &str) -> Option<&GameProfile> {
        self.games.iter().find(|g| g.matches_executable(exe_name))
    }

    /// The listed game an executable belongs to (the watcher's first tier).
    pub fn listed_by_executable(&self, exe_name: &str) -> Option<&GameProfile> {
        self.games.iter().take(self.listed).find(|g| g.matches_executable(exe_name))
    }

    pub fn by_id(&self, id: &GameId) -> Option<&GameProfile> {
        self.games.iter().find(|g| &g.id == id)
    }

    /// The display name for an id: a recorded game's, else a detected game's, else the id.
    pub fn name_of<'a>(&'a self, id: &'a GameId) -> &'a str {
        let detected = || self.detected.iter().find(|g| &g.id == id).map(|g| g.name.as_str());
        self.by_id(id).map(|g| g.name.as_str()).or_else(detected).unwrap_or(id.as_str())
    }

    /// Every remembered detected game, recorded or not.
    pub fn detected(&self) -> &[DetectedGame] {
        &self.detected
    }

    /// The remembered game a store sighting under `folder` belongs to: the one of that name,
    /// compared without case (module `detected`, Identity).
    pub fn detected_named(&self, folder: &str) -> Option<&DetectedGame> {
        self.detected.iter().find(|g| g.name.eq_ignore_ascii_case(folder))
    }

    /// The remembered game an executable belongs to.
    pub fn detected_by_executable(&self, exe_name: &str) -> Option<&DetectedGame> {
        self.detected.iter().find(|g| g.matches_executable(exe_name))
    }

    /// The id a new detected game gets from `base` ([`GameId::for_detected`]): free of every id
    /// the catalog holds, listed or detected, compared without case.
    pub fn new_detected_id(&self, base: &str) -> GameId {
        let holds = |id: &str| {
            let listed = self.games.iter().any(|g| g.id.as_str().eq_ignore_ascii_case(id));
            listed || self.detected.iter().any(|g| g.id.as_str().eq_ignore_ascii_case(id))
        };
        GameId::for_detected(base, holds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::WallTime;

    fn listed(id: &str, name: &str, exes: &[&str]) -> GameProfile {
        GameProfile {
            id: GameId::new(id),
            name: name.to_owned(),
            executables: exes.iter().map(|exe| (*exe).to_owned()).collect(),
            sources: Vec::new(),
        }
    }

    fn catalog() -> GameCatalog {
        GameCatalog::new(vec![
            listed("cs2", "Counter-Strike 2", &["cs2.exe"]),
            listed("the-finals", "THE FINALS", &["Discovery.exe"]),
            listed("deadlock", "Deadlock", &["deadlock.exe"]),
        ])
    }

    fn detected(id: &str, name: &str, exe: &str, record: bool) -> DetectedGame {
        DetectedGame {
            id: GameId::new(id),
            name: name.to_owned(),
            found: Discovery::Store(GameStore::Steam),
            executables: vec![exe.to_owned()],
            first_seen: WallTime::from_unix_millis(1),
            last_seen: WallTime::from_unix_millis(2),
            record,
            judged: true,
            misses: 0,
        }
    }

    #[test]
    fn executables_of_the_listed_games_match_without_case() {
        let catalog = catalog();
        assert_eq!(catalog.by_executable("CS2.EXE").map(|g| g.id.as_str()), Some("cs2"));
        assert_eq!(
            catalog.by_executable("discovery.exe").map(|g| g.id.as_str()),
            Some("the-finals")
        );
        assert!(catalog.by_executable("explorer.exe").is_none());
    }

    #[test]
    fn detected_ids_keep_the_case_and_take_a_suffix_when_taken() {
        let free = |_: &str| false;
        for (base, id) in [
            ("FPSAimTrainer", "FPSAimTrainer"),
            ("Deep Rock Galactic", "Deep-Rock-Galactic"),
            ("  Hades II: (Early Access)  ", "Hades-II-Early-Access"),
            ("東方", "game"),
            ("", "game"),
        ] {
            assert_eq!(GameId::for_detected(base, free).as_str(), id, "{base:?}");
        }
        let catalog =
            catalog().with_detected(&[detected("Deadlock-2", "Old Deadlock", "old.exe", true)]);
        // `deadlock` is listed and `Deadlock-2` detected: both compare without case.
        assert_eq!(catalog.new_detected_id("Deadlock").as_str(), "Deadlock-3");
        assert_eq!(catalog.new_detected_id("Cs2").as_str(), "Cs2-2");
        assert_eq!(catalog.new_detected_id("FPSAimTrainer").as_str(), "FPSAimTrainer");
    }

    #[test]
    fn detected_games_join_only_while_recorded_and_never_shadow_a_listed_game() {
        let games = [
            detected("FPSAimTrainer", "FPSAimTrainer", "FPSAimTrainer-Win64-Shipping.exe", true),
            detected("Blender", "Blender", "blender.exe", false),
            // A detected game that took a listed game's id and executable.
            detected("cs2", "Counter-Strike (detected)", "cs2.exe", true),
        ];
        let catalog = catalog().with_detected(&games);
        let aim = catalog.by_executable("fpsaimtrainer-win64-shipping.exe");
        assert_eq!(
            aim.map(|g| (g.id.as_str(), g.sources.as_slice())),
            Some(("FPSAimTrainer", &[][..]))
        );
        assert!(catalog.listed_by_executable("FPSAimTrainer-Win64-Shipping.exe").is_none());
        assert!(catalog.by_executable("blender.exe").is_none(), "not recorded");
        assert_eq!(catalog.detected_by_executable("BLENDER.EXE").map(|g| g.record), Some(false));
        assert_eq!(catalog.name_of(&GameId::new("Blender")), "Blender", "still named");
        assert_eq!(
            catalog.by_id(&GameId::new("cs2")).map(|g| g.name.as_str()),
            Some("Counter-Strike 2")
        );
        assert_eq!(
            catalog.detected_named("fpsaimtrainer").map(|g| g.id.as_str()),
            Some("FPSAimTrainer")
        );
        // A second call replaces the detected games.
        let again = catalog.with_detected(&[]);
        assert_eq!(again.detected(), []);
        assert_eq!(again.games().len(), 3);
    }
}
