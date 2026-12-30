//! Stats files (`bsp_model::game::GameSource::StatsFiles`): the file a game writes
//! into its own folder after each run, read back by the recorder while the game's session runs;
//! today KovaaK's and Aim Lab, whose run files the crates `game-kovaaks` and `game-aimlab` read
//! (`bsp_integration::StatsDef`).
//!
//! - **The folder** lies below the root the game names ([`find_stats`], `StatsRoot`). A Steam
//!   install is found like a push game's config folder (module `crate::steam_library`):
//!   `<install folder>/<stats folder>` in the libraries in Valve's order, the first that exists.
//!   A game that keeps one folder per player under the user's `AppData\LocalLow`
//!   ([`local_low`]) has its root in the player's folder whose stats folder was written last:
//!   the player who last finished a run. The place is looked up when the watch starts, so at
//!   each start of the game's session. The recorder only reads in the folder: it asks Windows to
//!   signal changes in it, lists it and reads run files, each opened for reading with every
//!   share mode, so the game's writes and deletes never wait for it (rule `anticheat`: no
//!   process, no memory, only files the game writes for the player).
//! - **The history** (`bsp_integration::HistoryDef`, module `thread`, The history): a game whose
//!   folder keeps only its latest runs names its own `SQLite` database of every run below the
//!   same root. The stats thread opens it read-only for one statement when a new run's series
//!   has no best yet, and closes it at once.
//! - **The watch** ([`StatsThread`], module `thread`): the thread sleeps until Windows
//!   signals a change in the folder, then lists it (about 12 ms for 11,313 KovaaK's
//!   files). It looks every [`WATCH_EVERY`] only while a run file is still being
//!   written or the folder cannot be watched, and then lists the folder only when its last
//!   write moved, which it does when a file is created in it (NTFS),
//!   or while a file is still being written.
//! - **Runs and highscores** (module `watcher`): the first listing is the baseline, so the runs
//!   before the watch started are history; every run file written after it is a new run. A run
//!   whose score is higher than the best earlier run of its series (a scenario, a task) in the
//!   folder and in the history is a highscore ([`StatsUpdate::Highscore`]), and so is the first
//!   run of a series, which beats no earlier one. Every other run is a
//!   [`StatsUpdate::Run`] with the best it did not beat, for the log. A series' best is read
//!   once from its earlier run files and the history and then kept.
//! - **States.** The sink hears [`StatsUpdate::Watching`] once the folder reads, and
//!   [`StatsUpdate::Failed`] once when the folder or a run file in it does not read, until the
//!   folder reads again and the next run reads. A history that did not answer for a run is a
//!   [`StatsUpdate::HistoryUnread`] before that run's update and no failure of the watch: the
//!   run was judged by the folder alone.
//! - **Time.** Every run carries its end on the wall clock, the one its file states or else the
//!   file's last write, and its length; the engine maps the wall time to its clock. Nothing here
//!   reads a clock.
//! - **Facets.** Every run carries the facts its file states of it
//!   (`bsp_integration::StatsRun::facets`), a highscore or not: a clip the user saves of a run
//!   that set no highscore is filed under them too.

mod history;
mod thread;
mod watcher;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bsp_i18n::t;
use bsp_integration::{Game, StatsDef, StatsRoot};
use bsp_model::clip::Facet;
use bsp_model::game::GameId;
use bsp_model::time::{TimeSpan, WallTime};

use crate::{platform, steam_library};

pub use thread::{HISTORY_BUSY, StatsCounts, StatsThread, WATCH_EVERY};

/// What a stats thread reports (module doc, States).
#[derive(Clone, Debug, PartialEq)]
pub enum StatsUpdate {
    /// The folder reads: at the start, and again after a failure.
    Watching(GameId),
    /// The folder or a run file in it does not read; once until both read again.
    Failed(GameId, String),
    /// A run beat the best earlier run of its series, or was its first.
    Highscore(GameId, Highscore),
    /// A run did not beat the best earlier run of its series.
    Run(GameId, Run),
    /// The game's history did not answer for the run whose update follows: why (module doc,
    /// States).
    HistoryUnread(GameId, String),
}

impl StatsUpdate {
    /// The game whose folder this came from.
    pub fn game(&self) -> &GameId {
        match self {
            Self::Watching(game)
            | Self::Failed(game, _)
            | Self::Highscore(game, _)
            | Self::Run(game, _)
            | Self::HistoryUnread(game, _) => game,
        }
    }
}

/// A run that did not beat its series' best (module doc, Runs and highscores).
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The title its clip would have had (`bsp_integration::StatsRun::title`).
    pub title: String,
    /// The best earlier score of its series, as good as or better than the run's.
    pub best: f64,
    /// How long the run took, from its start to its end.
    pub length: TimeSpan,
    /// When the run ended (module doc, Time).
    pub ended: WallTime,
    /// The facts its file states of it (module doc, Facets).
    pub facets: Vec<Facet>,
}

/// A run that beat its series' best or was its first (module doc, Runs and highscores).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Highscore {
    /// How long the run took, from its start to its end.
    pub run: TimeSpan,
    /// The title of its clip (`bsp_integration::StatsRun::title`).
    pub title: String,
    /// When the run ended (module doc, Time).
    pub ended: WallTime,
    /// The facts its file states of it (module doc, Facets).
    pub facets: Vec<Facet>,
}

/// Where the games' roots are looked for (module doc, The folder).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatsRoots {
    /// The Steam client's folder; `None` when Steam never ran for this user.
    pub steam: Option<PathBuf>,
    /// The user's `AppData\LocalLow` ([`local_low`]).
    pub local_low: Option<PathBuf>,
}

/// Where one game's stats files are (module doc, The folder, The history).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatsPlace {
    /// The stats folder.
    pub folder: PathBuf,
    /// The game's history database, for a game that has one; the file need not exist.
    pub history: Option<PathBuf>,
}

/// The user's `AppData\LocalLow`, where Unity games keep their own data; `None` when Windows
/// names none.
pub fn local_low() -> Option<PathBuf> {
    platform::local_low().ok()
}

/// The stats folder of `game`, and its history, below the root its integration names; why not,
/// when the game reads no stats files or its folder is not there (module doc, The folder).
pub fn find_stats(game: &Game, roots: &StatsRoots) -> Result<StatsPlace, String> {
    let name = game.name;
    let def = game.stats.as_ref().ok_or_else(|| t!("stats.none", game = name))?;
    let root = match def.root {
        StatsRoot::SteamInstall(install_dir) => {
            let steam = roots.steam.as_deref().ok_or_else(|| t!("stats.no_steam"))?;
            let app_id = game.steam_app_id.ok_or_else(|| t!("stats.no_app", game = name))?;
            let libraries = steam_library::read_libraries(steam);
            steam_root_in(def, app_id, install_dir, &libraries, steam, Path::is_dir)
                .ok_or_else(|| t!("stats.no_library", game = name))?
        }
        StatsRoot::LocalLowPlayers(path) => {
            let local_low = roots.local_low.as_deref().ok_or_else(|| t!("stats.no_local_low"))?;
            let players = path.iter().fold(local_low.to_path_buf(), |dir, part| dir.join(part));
            last_written(players_in(&players, def)).ok_or_else(|| {
                t!("stats.no_run", game = name, folder = players.display().to_string())
            })?
        }
    };
    let history = def.history.map(|history| below(&root, history.database));
    Ok(StatsPlace { folder: below(&root, def.folder), history })
}

/// `parts` below `root`.
fn below(root: &Path, parts: &[&str]) -> PathBuf {
    parts.iter().fold(root.to_path_buf(), |path, part| path.join(part))
}

/// The folders in `players` that hold `def`'s stats folder, each with that folder's last write;
/// a folder that does not list has none.
fn players_in(players: &Path, def: &StatsDef) -> Vec<(PathBuf, SystemTime)> {
    let Ok(entries) = fs::read_dir(players) else { return Vec::new() };
    entries
        .filter_map(|entry| {
            let player = entry.ok()?.path();
            let meta = fs::metadata(below(&player, def.folder)).ok()?;
            let written = meta.modified().ok().filter(|_| meta.is_dir())?;
            Some((player, written))
        })
        .collect()
}

/// The player's folder whose stats folder was written last; of two written at once, the one
/// whose name sorts last.
fn last_written(players: Vec<(PathBuf, SystemTime)>) -> Option<PathBuf> {
    players.into_iter().max_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0))).map(|(player, _)| player)
}

/// The install folder `install_dir` of Steam app `app_id` among the libraries of `libraryfolders`
/// (the list's text) and the Steam folder `steam`: the first whose stats folder of `def` passes
/// `is_dir`.
fn steam_root_in(
    def: &StatsDef,
    app_id: u32,
    install_dir: &str,
    libraryfolders: &str,
    steam: &Path,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    steam_library::install_dirs(libraryfolders, steam, app_id, install_dir)
        .into_iter()
        .find(|game| is_dir(&below(game, def.folder)))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const LIBRARIES: &str = r#""libraryfolders"
{
    "0" { "path" "C:\Program Files (x86)\Steam" "apps" { "228980" "1" } }
    "1" { "path" "D:\SteamLibrary" "apps" { "824270" "1" "730" "1" } }
}
"#;

    fn game(id: &str) -> &'static Game {
        bsp_games::by_id(&GameId::new(id)).expect("a registered game")
    }

    fn install_of(library: &str) -> PathBuf {
        Path::new(library).join(r"steamapps\common\FPSAimTrainer")
    }

    /// The install is the one in the library that lists the game, else any other whose stats
    /// folder is there, and a game without stats files has no place.
    #[test]
    fn a_steam_games_stats_folder_is_found_in_the_library_that_lists_the_game() {
        let kovaaks = game("kovaaks");
        let (def, app) = (kovaaks.stats.as_ref().unwrap(), kovaaks.steam_app_id.unwrap());
        let steam = Path::new(r"C:\Program Files (x86)\Steam");
        let find = |is_dir: &dyn Fn(&Path) -> bool| {
            steam_root_in(def, app, "FPSAimTrainer", LIBRARIES, steam, is_dir)
        };
        assert_eq!(find(&|_| true), Some(install_of(r"D:\SteamLibrary")));
        let moved = install_of(r"C:\Program Files (x86)\Steam");
        let stats = moved.join(r"FPSAimTrainer\stats");
        assert_eq!(find(&|dir| dir == stats), Some(moved), "moved by hand");
        assert_eq!(find(&|_| false), None, "not installed, or never run");

        let roots = StatsRoots { steam: Some(steam.to_path_buf()), local_low: None };
        let cs2 = find_stats(game("cs2"), &roots);
        assert_eq!(cs2, Err("Counter-Strike 2 writes no stats files".to_owned()));
        let no_steam = find_stats(kovaaks, &StatsRoots::default());
        assert_eq!(no_steam, Err("Steam was not found".to_owned()));
    }

    /// Of the players' folders the one whose stats folder was written last is the root; of two
    /// written at once, the one whose name sorts last.
    #[test]
    fn the_player_who_last_finished_a_run_is_the_root() {
        let at = |secs| std::time::UNIX_EPOCH + Duration::from_secs(secs);
        let player = |name: &str, secs| (PathBuf::from(name), at(secs));
        let players = vec![player("A1", 30), player("B2", 50), player("C3", 40)];
        assert_eq!(last_written(players), Some(PathBuf::from("B2")));
        let tied = vec![player("B2", 50), player("A1", 50)];
        assert_eq!(last_written(tied), Some(PathBuf::from("B2")));
        assert_eq!(last_written(Vec::new()), None);
    }

    /// Aim Lab's place is the replay folder of the player who has one, with the history beside
    /// it, also while the database is not there; a player's folder without a replay folder is
    /// none, and so are no players at all.
    #[test]
    fn a_local_low_game_is_found_in_the_folder_of_the_player_with_a_stats_folder() {
        let dir = std::env::temp_dir().join(format!("bsp-events-{}-players", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        let aimlab = game("aimlab");
        let roots = StatsRoots { steam: None, local_low: Some(dir.clone()) };
        let users = dir.join(r"Statespace\aimlab_tb\Users");
        let nobody = format!("Aimlabs has saved no run below {} yet", users.display());
        assert_eq!(find_stats(aimlab, &roots), Err(nobody.clone()), "never started");
        fs::create_dir_all(users.join(r"0000000000000000\LocalDB")).unwrap();
        fs::write(users.join("steam_autocloud.vdf"), "").unwrap();
        assert_eq!(find_stats(aimlab, &roots), Err(nobody), "signed in, no run finished");

        let player = users.join("FFFFFFFFFFFFFFFF");
        fs::create_dir_all(player.join("Replay")).unwrap();
        let place = StatsPlace {
            folder: player.join("Replay"),
            history: Some(player.join(r"LocalDB\Klutch.bytes")),
        };
        assert_eq!(find_stats(aimlab, &roots), Ok(place));
        let no_local_low = find_stats(aimlab, &StatsRoots::default());
        assert_eq!(no_local_low, Err(r"AppData\LocalLow was not found".to_owned()));
        fs::remove_dir_all(&dir).unwrap();
    }
}
