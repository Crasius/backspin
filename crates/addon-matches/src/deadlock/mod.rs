//! Deadlock's matches. The game has no feed of its own, so:
//!
//! - **That a match ran, its number and its times** come from the log the game writes itself
//!   ([`log`]), once the user set `-condebug`.
//! - **How it went** comes after the match, from Valve's summary of it ([`summary`]).
//! - **The pictures** come from the game's files on this PC ([`art`]).
//!
//! Nothing here reads the screen, so what the user changed on the game's look does not matter, and
//! nothing touches the running game or writes into its folder. All of it is behind a switch that
//! starts off ([`crate::prefs`]).

pub mod art;
pub mod follow;
mod log;
pub mod shop;
pub mod summary;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::{fs, io};

use bsp_events::gsi_config;
use bsp_i18n::language;
use bsp_integration::{Game, GsiDef, GsiTrackerDef};
use bsp_model::time::utc_offset_minutes;
use bsp_store::atomic::write_json;
use bsp_store::steam;
use serde::{Deserialize, Serialize};

use self::log::Log;
use self::shop::Items;
use self::summary::{Heroes, Summary};
use crate::cs2::NoTracker;
use crate::feeds::Feed;

/// How long after a match's end a clip of it may still be saved, in milliseconds.
const AFTER: i64 = 60_000;
/// How long the log may tell nothing before its match counts as left, in milliseconds (our own:
/// the longest silence in a real match was three minutes).
const SILENT: i64 = 6 * 60_000;
/// The wait before the summary is asked for, which doubles with every try up to [`SELDOM`], in
/// milliseconds (our own; the service has a limit all its users share).
const SOON: i64 = 60_000;
const SELDOM: i64 = 30 * 60_000;
/// How long after a match its summary is still asked for (our own).
const OLD: i64 = 3 * 86_400_000;
/// How much later than the service the log may put a match's start: the way into it. A later one
/// is where the user came back.
const LOADING: i64 = 60_000;
/// What usually lies between the two (measured on a real match).
const USUAL: i64 = 17_000;
/// How long the log may lag behind the game's other files before it counts as not written.
const STALE: i64 = 10 * 60_000;
/// The heroes' names among the matches asked for.
const NO_MATCH: i64 = 0;
const NAMES: &str = "heroes.ledger";
const SHOP: &str = "items.ledger";
/// How often a match that is told is asked for again while its items are missing (our own).
const AGAIN: u32 = 4;

/// Where Deadlock keeps its files. It posts nothing: the definition only finds the folder.
pub static GAME: Game = Game {
    gsi: Some(GsiDef {
        install_dir: "Deadlock",
        config_dir: &["game", "citadel", "cfg"],
        config_dir_may_be_missing: false,
        launch_option: None,
        components: &[],
        tracker: GsiTrackerDef::of::<NoTracker>(),
    }),
    ..Game::listed("deadlock", "Deadlock", &["deadlock.exe"], Some(1_422_450))
};

/// The game's `citadel` folder, if it is installed.
pub fn folder() -> Option<PathBuf> {
    let config = gsi_config::find_config_dir(&GAME, &steam::steam_folder()?)?;
    Some(config.parent()?.to_owned())
}

/// The accounts that played on this PC, the last one first: the game keeps a file of each.
fn accounts(game: &Path) -> Vec<(i64, i64)> {
    let files = fs::read_dir(game).into_iter().flatten().flatten();
    let mut accounts: Vec<(i64, i64)> = files
        .filter_map(|file| {
            let name = file.file_name();
            let id = name.to_str()?.strip_prefix("cache_")?.strip_suffix(".soc")?.parse().ok()?;
            Some((changed(&file.path())?, id))
        })
        .collect();
    accounts.sort_unstable_by(|one, other| other.cmp(one));
    accounts
}

/// When `file` was last written, in milliseconds since the Unix epoch.
fn changed(file: &Path) -> Option<i64> {
    let at = fs::metadata(file).ok()?.modified().ok()?;
    i64::try_from(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()).ok()
}

/// Whether the game in the folder `game` ran without writing its log.
fn is_silent(game: &Path) -> bool {
    let log = changed(&game.join("console.log")).unwrap_or_default();
    accounts(game).first().is_some_and(|(played, _)| log + STALE < *played)
}

/// One match. Times are milliseconds since the Unix epoch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    /// The game's number of it.
    pub id: i64,
    pub started: i64,
    /// When it was last known to run.
    pub ended: i64,
    pub over: bool,
    /// `None` until the service told ([`summary`]).
    #[serde(default)]
    pub summary: Option<Summary>,
}

impl Played {
    /// Whether its summary is still to come at `now`.
    fn is_waiting(&self, now: i64) -> bool {
        self.over && self.summary.is_none() && now - self.ended < OLD
    }

    /// Whether a clip saved at `created` is from this match.
    fn holds(&self, created: i64) -> bool {
        (self.started..=self.ended + AFTER).contains(&created)
    }
}

/// The matches, in the order they were played, one JSON file each.
pub struct Games {
    folder: PathBuf,
    list: Vec<Played>,
    log: Log,
    /// The heroes by language.
    names: BTreeMap<String, Heroes>,
    /// The items, and the language they are in.
    shop: (String, Items),
    /// How often the summary of a match was asked for, and when the last time.
    tries: HashMap<i64, (u32, i64)>,
}

impl Games {
    /// The matches kept in `folder`; a file that does not read is left alone and skipped.
    pub fn open(folder: PathBuf) -> Self {
        let files = fs::read_dir(&folder).into_iter().flatten().flatten().map(|file| file.path());
        let files = files.filter(|path| path.extension().is_some_and(|ext| ext == "json"));
        let read = |path: PathBuf| {
            let played = serde_json::from_slice(&fs::read(&path).ok()?);
            let warn = |error: &_| tracing::warn!("{} does not read: {error}", path.display());
            played.inspect_err(warn).ok()
        };
        let mut list: Vec<Played> = files.filter_map(read).collect();
        // The log says so again if the last one still runs.
        for played in &mut list {
            played.over = true;
        }
        list.sort_by_key(|played| played.started);
        let names = fs::read(folder.join(NAMES)).ok();
        let names = names.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        let shop = fs::read(folder.join(SHOP)).ok();
        let shop = shop.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        Self { folder, list, log: Log::default(), names, shop, tries: HashMap::new() }
    }

    /// Where the matches are kept.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn all(&self) -> &[Played] {
        &self.list
    }

    /// The match a clip saved at `created` is from.
    pub fn of_clip(&self, created: i64) -> Option<&Played> {
        self.list.iter().rev().find(|played| played.holds(created))
    }

    /// No match counts as running until the log says so again.
    pub fn close(&mut self) {
        for played in &mut self.list {
            played.over = true;
        }
    }

    pub fn is_running(&self) -> bool {
        self.list.last().is_some_and(|last| !last.over)
    }

    /// When the last match was last known to run.
    pub fn last_ended(&self) -> Option<i64> {
        self.list.last().map(|last| last.ended)
    }

    /// The heroes in the app's language, else in another one.
    pub fn heroes(&self) -> Option<&Heroes> {
        self.names.get(language().tag).or_else(|| self.names.values().next())
    }

    /// The items in the app's language; none while they are in another one.
    fn shop(&self) -> Items {
        let (tag, items) = &self.shop;
        if tag == language().tag { items.clone() } else { Items::new() }
    }

    /// The languages the heroes' names are to be asked for in at `now`: the app's, and English for
    /// the tags, which stay in the clips.
    fn lacks_names(&self, now: i64) -> Vec<&'static str> {
        let is_shown = self.list.iter().any(|played| played.summary.is_some());
        let is_first = self.names.is_empty() && self.due(now).is_some();
        let is_due = is_first || (is_shown && self.is_time(NO_MATCH, now, 0));
        if !is_due {
            return Vec::new();
        }
        let own = language().tag;
        let wanted = ["en"].into_iter().chain(Some(own).filter(|tag| *tag != "en"));
        wanted.filter(|tag| !self.names.contains_key(*tag)).collect()
    }

    /// Takes the matches the log in the folder `game` tells at `now`.
    pub fn follow(&mut self, game: &Path, now: i64) -> io::Result<()> {
        let file = game.join("console.log");
        let seen = match self.log.look(&file, utc_offset_minutes()) {
            Ok(seen) => seen.to_vec(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        // The game was started again since, or its log is gone.
        for played in &mut self.list {
            played.over |= seen.iter().all(|of| of.id != played.id);
        }
        let written = changed(&file).unwrap_or(now);
        for of in seen {
            // A match the game was closed in ends with the log.
            let is_left = now - written > SILENT;
            let (ended, over) = (of.ended.unwrap_or(written), of.ended.is_some() || is_left);
            let known = self.list.iter().position(|played| played.id == of.id);
            let mut played = match known.and_then(|at| self.list.get(at)) {
                Some(known) => known.clone(),
                None => Played { id: of.id, started: of.started, ended, over, summary: None },
            };
            if played.summary.is_none() {
                played.ended = played.ended.max(ended);
                played.over = over;
            }
            self.keep(&played)?;
        }
        Ok(())
    }

    /// Writes `played` when it is new or changed.
    fn keep(&mut self, played: &Played) -> io::Result<()> {
        let known = self.list.iter_mut().find(|known| known.id == played.id);
        match known {
            Some(known) if known == played => return Ok(()),
            Some(known) => *known = played.clone(),
            None => self.list.push(played.clone()),
        }
        self.list.sort_by_key(|played| played.started);
        write_json(&self.folder.join(format!("{}.json", played.id)), played)
    }

    /// The newest match whose summary is to be asked for at `now`: it is still to come, or it was
    /// told before the items were kept.
    fn due(&self, now: i64) -> Option<&Played> {
        let lacks_items = |played: &Played| {
            let tries = self.tries.get(&played.id).map_or(0, |(tries, _)| *tries);
            tries < AGAIN && played.summary.as_ref().is_some_and(|of| !of.has_items)
        };
        let is_due = |played: &&Played| {
            (played.is_waiting(now) || lacks_items(played))
                && self.is_time(played.id, now, played.ended)
        };
        self.list.iter().rev().find(is_due)
    }

    /// Whether `id` may be asked for (again) at `now`; the first wait counts from `since`.
    fn is_time(&self, id: i64, now: i64, since: i64) -> bool {
        let (tries, asked) = self.tries.get(&id).copied().unwrap_or((0, since));
        now - asked >= (SOON << tries.min(10)).min(SELDOM)
    }

    /// Whether the match that ran at `at` may still get its summary within `longest` of its end.
    pub fn is_open(&self, at: i64, now: i64, longest: i64) -> bool {
        let played = self.of_clip(at);
        played.is_some_and(|played| played.is_waiting(now) && now - played.ended < longest)
    }

    /// Notes that the summary of the match `id` is asked for at `now`.
    fn asked(&mut self, id: i64, now: i64) {
        let (tries, asked) = self.tries.entry(id).or_default();
        (*tries, *asked) = (*tries + 1, now);
    }

    /// Takes the summary of the match `id`, which began at `start` by the service.
    fn take(&mut self, id: i64, (summary, feed, start): (Summary, Feed, i64)) -> io::Result<()> {
        let Some(mut played) = self.list.iter().find(|played| played.id == id).cloned() else {
            return Ok(());
        };
        if played.started - start > LOADING {
            played.started = start + USUAL;
        }
        crate::feeds::keep(&self.folder, id, &feed)?;
        played.summary = Some(summary);
        self.keep(&played)
    }

    /// Takes the items in the language `tag`.
    fn sell(&mut self, tag: &str, items: Items) -> io::Result<()> {
        self.shop = (tag.to_owned(), items);
        write_json(&self.folder.join(SHOP), &self.shop)
    }

    /// Takes the heroes in the language `tag`.
    fn name(&mut self, tag: &str, heroes: Heroes) -> io::Result<()> {
        self.names.insert(tag.to_owned(), heroes);
        write_json(&self.folder.join(NAMES), &self.names)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const START: i64 = 1_798_314_312_000;

    /// The folder of a game that wrote the log of one match, over or not.
    fn game(name: &str, over: bool) -> (PathBuf, Games) {
        let root = std::env::temp_dir().join(format!("bsp-dl-{}-{name}", std::process::id()));
        drop(fs::remove_dir_all(&root));
        fs::create_dir_all(&root).unwrap();
        let line = |text: &str| format!("12/26 15:45:12 {text}\n");
        let mut log = line("Lobby 1 for Match 161 created");
        log += &line("OnGameStateChanged: GameInProgress (7)");
        if over {
            log += &line("OnGameStateChanged: PostGame (8)");
        }
        fs::write(root.join("console.log"), log).unwrap();
        let games = Games::open(root.join("kept"));
        (root, games)
    }

    /// `games` with the real match of [`summary::tests`] told.
    pub fn told(folder: PathBuf) -> Games {
        let mut games = Games::open(folder);
        let ended = START + 559_000;
        let played = Played { id: 161, started: START, ended, over: true, summary: None };
        games.keep(&played).unwrap();
        let heroes = summary::tests::heroes();
        let text = summary::tests::MATCH.as_bytes();
        games.name("en", heroes.clone()).unwrap();
        games
            .take(
                161,
                summary::read(text, &[11], Some(559_000), (&heroes, &shop::tests::shop())).unwrap(),
            )
            .unwrap();
        games
    }

    #[test]
    fn a_match_is_followed_until_it_is_over() {
        let (root, mut games) = game("follow", false);
        let now = changed(&root.join("console.log")).unwrap();
        games.follow(&root, now).unwrap();
        assert!(games.is_running());
        assert!(games.due(now + OLD / 2).is_none(), "it still runs");
        games.follow(&root, now + SILENT + 1).unwrap();
        assert!(!games.is_running(), "the game was closed in it");
        fs::remove_dir_all(root).unwrap();
        let (root, mut games) = game("over", true);
        games.follow(&root, now).unwrap();
        assert!(!games.is_running());
        assert_eq!(Games::open(root.join("kept")).list, games.list, "it is kept");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_match_the_new_log_does_not_tell_is_over() {
        let (root, mut games) = game("crash", false);
        let now = changed(&root.join("console.log")).unwrap();
        games.follow(&root, now).unwrap();
        assert!(games.is_running());
        fs::write(root.join("console.log"), "12/26 15:50:00 a new start of the game\n").unwrap();
        games.follow(&root, now).unwrap();
        assert!(!games.is_running(), "the game crashed and was started again");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_summary_is_asked_for_ever_more_seldom() {
        let root = std::env::temp_dir().join(format!("bsp-dl-{}-due", std::process::id()));
        drop(fs::remove_dir_all(&root));
        let mut games = Games::open(root.clone());
        let played = Played { id: 1, started: 0, ended: 0, over: true, summary: None };
        games.keep(&played).unwrap();
        let mut asked = Vec::new();
        for now in (0..OLD * 2).step_by(30_000) {
            if games.due(now).is_some() {
                games.asked(1, now);
                asked.push(now / 60_000);
            }
        }
        assert_eq!(asked[..7], [1, 3, 7, 15, 31, 61, 91]);
        assert!(asked.last().unwrap() * 60_000 < OLD);
        assert!(games.is_open(0, 60_000, SELDOM) && !games.is_open(0, SELDOM, SELDOM));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_match_told_without_its_items_is_asked_for_again_a_few_times() {
        let root = std::env::temp_dir().join(format!("bsp-dl-{}-items", std::process::id()));
        drop(fs::remove_dir_all(&root));
        let mut games = told(root.clone());
        let now = START + OLD * 9;
        assert!(games.due(now).is_none(), "it has them");
        let mut old = games.list[0].clone();
        old.summary.as_mut().unwrap().has_items = false;
        games.keep(&old).unwrap();
        for at in 0..AGAIN {
            let now = now + i64::from(at) * SELDOM;
            assert!(games.due(now).is_some(), "however old it is");
            games.asked(161, now);
        }
        assert!(games.due(now + OLD).is_none());
        games.sell(language().tag, shop::tests::shop()).unwrap();
        assert_eq!(Games::open(root.clone()).shop(), shop::tests::shop(), "they are kept");
        games.sell("xx", shop::tests::shop()).unwrap();
        assert_eq!(games.shop(), Items::new(), "of another language");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_match_the_user_came_back_to_began_earlier_than_the_log_says() {
        let root = std::env::temp_dir().join(format!("bsp-dl-{}-back", std::process::id()));
        drop(fs::remove_dir_all(&root));
        let mut games = told(root.clone());
        assert_eq!(games.list[0].started, START);
        let mut late = Played { summary: None, ..games.list[0].clone() };
        late.started += 300_000;
        games.keep(&late).unwrap();
        let heroes = summary::tests::heroes();
        let text = summary::tests::MATCH.as_bytes();
        games
            .take(161, summary::read(text, &[11], None, (&heroes, &shop::tests::shop())).unwrap())
            .unwrap();
        assert_eq!(games.list[0].started, START);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_game_that_writes_no_log_is_noticed() {
        let (root, _) = game("silent", true);
        assert!(!is_silent(&root), "nobody played yet");
        fs::write(root.join("cache_11.soc"), "").unwrap();
        assert!(!is_silent(&root));
        assert_eq!(accounts(&root).first().map(|(_, id)| *id), Some(11));
        fs::remove_file(root.join("console.log")).unwrap();
        assert!(is_silent(&root));
        fs::remove_dir_all(root).unwrap();
    }
}
