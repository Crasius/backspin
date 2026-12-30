//! Every game this process knows: the games with an integration, each from its package
//! (`addons/<id>/addon.json`, `game/`), and the games known by name only, listed here. The
//! recorder, the app and the tools ask this crate; none of them names a game.
//!
//! - **From packages.** A program calls [`load_installed`] at its start with the packages of games it found,
//!   and again whenever the user switched one on or off. A package holds what the game's crate
//!   declares ([`Game::to_json`]), so nothing here links one. Only the tests and `detect-eval` do
//!   (feature `from-crates`, module `crates`): they take each crate's `GAME` through the same data
//!   form, so what they check is what a package says.
//! - **On and off.** A game whose add-on is off is still known by its name
//!   ([`Game::by_name_only`]): it is recorded and clipped by hotkey, without auto clips. Its words
//!   stay, so the clips it made still read right ([`name_words`]).
//! - **New rules of a game count at once.** A package that says something else of its game, or
//!   whose screen rules are others, is read anew and takes the place of the
//!   version before. What goes on with the old one meanwhile is its user's business (the engine's
//!   `detect`, New rules). One that does not read, or that the caller's check refuses ([`Fits`]),
//!   leaves the version before at work, and [`Problem`] says so once for each such version.
//! - **Never freed.** An event names its kind by a reference (`bsp_model::event::EventKind`), so
//!   what a package said stays for the rest of the process, and a version that comes back is not
//!   read twice. Bound: [`MOST_GAMES`] games and versions of them, of at most [`MOST_BYTES`] each;
//!   ours take 10 to 30 KB. The pictures are not among it ([`builtin_art`] says where they lie).
//! - **A game from elsewhere brings its screen rules only.** The recorder opens files, ports and
//!   connections for our games alone, and no name in a description leads out of its folder: the one
//!   check is `bsp_integration::Description`.
//! - **Whose game it is.** An id that Backspin ships or lists is its own, whatever is switched on. Of
//!   two strangers with one id the package that is on counts, so one that is off takes nothing.
//! - **Adding a game.** A game with an integration: a crate `crates/game-<id>` exporting a
//!   `GAME` (`bsp_integration::Game`), a package `addons/<id>`, one line in `ORDER` and one in
//!   module `crates`. Its `GAME` says what each source delivers and which HUD elements its screen
//!   rules read (`bsp_integration::SourceAbout`, `HudElement`). A game known by name only: one
//!   line in `LISTED`. The engine, the settings and the status pages follow from the `Game`
//!   alone; the tests below hold every game to the contract, those of `events_tests.rs` its event
//!   declarations to their rules and those of `about_tests.rs` what it says of its sources to its
//!   data.
//! - **The order** (`ORDER`) is the catalog's: the settings list the games in it, and an
//!   executable of two games resolves to the first. A game from elsewhere comes after ours.
//! - **Executable names and Steam app ids** of the games known by name: `docs/games.md`, with
//!   their sources; a game Steam does not sell (League of Legends, Fortnite, Escape from
//!   Tarkov) has none and shows its name on a plain tile. The Steam ids of PUBG, Rainbow Six
//!   Siege, Marvel Rivals and Rocket League are those of their store pages,
//!   each with a folder of that id in a Steam library cache; Rainbow Six Siege's is not tested.

#[cfg(feature = "from-crates")]
pub mod crates;
mod needs;

use std::fmt;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, PoisonError, RwLock, RwLockReadGuard};

use bsp_i18n::Text;
use bsp_integration::{Description, Game, HudNeeds};
use bsp_model::game::{GameCatalog, GameId};
use bsp_store::AppPaths;
use bsp_store::packages::{self, Choices, Found};

pub use self::needs::Needs;
pub use bsp_store::packages::GAME_FOLDER;

/// The most games and versions of them one process knows (our own number; crate doc, Never freed).
pub const MOST_GAMES: usize = 128;
/// The most a game's facts and its HUD files take each (our own number: ours are far below).
pub const MOST_BYTES: usize = 4 << 20;

/// The catalog's order of our games (crate doc).
const ORDER: [&str; 17] = [
    "cs2",
    "the-finals",
    "battlefield-6",
    "valorant",
    "apex-legends",
    "fortnite",
    "overwatch",
    "league-of-legends",
    "rocket-league",
    "pubg",
    "rainbow-six-siege",
    "marvel-rivals",
    "deadlock",
    "dota-2",
    "kovaaks",
    "aimlab",
    "escape-from-tarkov",
];

/// The games known by name only.
static LISTED: &[&Game] = &[
    &Game::listed("fortnite", "Fortnite", &["FortniteClient-Win64-Shipping.exe"], None),
    &Game::listed("rocket-league", "Rocket League", &["RocketLeague.exe"], Some(252_950)),
    &Game::listed("pubg", "PUBG: Battlegrounds", &["TslGame.exe"], Some(578_080)),
    &Game::listed(
        "rainbow-six-siege",
        "Rainbow Six Siege",
        &["RainbowSix.exe", "RainbowSix_Vulkan.exe"],
        Some(359_550),
    ),
    &Game::listed(
        "marvel-rivals",
        "Marvel Rivals",
        &["Marvel-Win64-Shipping.exe"],
        Some(2_767_030),
    ),
    &Game::listed("escape-from-tarkov", "Escape from Tarkov", &["EscapeFromTarkov.exe"], None),
];

/// What the package of a game's add-on says of it.
#[derive(Clone, Copy, Debug)]
pub struct Package<'a> {
    /// The game as its add-on wrote it ([`Game::to_json`]).
    pub json: &'a str,
    /// The add-on that brings it. An update of it lies in another folder.
    pub addon: &'a str,
    /// The package's folder `game`, with the HUD files and the pictures.
    pub folder: &'a Path,
    /// Whether the package is ours (crate doc, A game from elsewhere).
    pub is_ours: bool,
    /// Whether the user has the add-on on.
    pub is_on: bool,
}

impl Package<'_> {
    /// What tells this version of the game from every other: its facts and its screen rules. Its
    /// code and its pictures are not among them, since nothing here holds those.
    fn version(&self) -> u64 {
        let mut own = DefaultHasher::new();
        (self.json, packages::rules_stamp(self.folder)).hash(&mut own);
        own.finish()
    }
}

/// Says why the new version of a game cannot take the place of the one that works; none for a
/// program that reads no screen rules, which takes every version.
pub type Fits<'a> = Option<&'a dyn Fn(&'static Game) -> Result<(), String>>;

/// A package whose game did not count, for the log; its text names the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The game whose version before goes on.
    pub goes_on: Option<&'static str>,
    pub why: String,
    folder: PathBuf,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.folder.display(), self.why)?;
        self.goes_on.map_or(Ok(()), |game| write!(f, "; {game} goes on with the rules before"))
    }
}

/// A game this process knows.
#[derive(Clone, Debug)]
struct Known {
    /// With its integration, if it has one.
    whole: &'static Game,
    /// As it is while its add-on is off.
    named: &'static Game,
    is_on: bool,
    /// [`Package::addon`]; empty for a game known by name only, which has no folder either.
    addon: String,
    folder: Option<PathBuf>,
    /// [`Package::version`]; zero for a game known by name only.
    version: u64,
    /// Why the caller's check refused it: it never counts.
    refused: Option<String>,
}

impl Known {
    const fn listed(game: &'static Game) -> Self {
        Self {
            whole: game,
            named: game,
            is_on: true,
            addon: String::new(),
            folder: None,
            version: 0,
            refused: None,
        }
    }

    /// Whether both are the same version from the same place.
    fn is(&self, other: &Self) -> bool {
        std::ptr::eq(self.whole, other.whole) && self.folder == other.folder
    }

    const fn now(&self) -> &'static Game {
        if self.is_on { self.whole } else { self.named }
    }
}

/// Everything read so far.
#[derive(Clone, Debug, Default)]
struct Shelf {
    /// Every game, once and in the catalog's order.
    games: Vec<Known>,
    /// What other packages of the same games and other versions of these said: read, and not what
    /// counts now.
    aside: Vec<Known>,
    /// Per folder the version whose problem was told last.
    told: Vec<(PathBuf, u64)>,
}

impl Shelf {
    fn iter(&self) -> std::slice::Iter<'_, Known> {
        self.games.iter()
    }
}

/// Only [`load`] writes it.
static KNOWN: LazyLock<RwLock<Shelf>> = LazyLock::new(|| {
    let listed = LISTED.iter().map(|game| Known::listed(game));
    let shelf = Shelf { games: listed.collect(), ..Shelf::default() };
    #[cfg(feature = "from-crates")]
    let shelf = crates::with_shipped(shelf);
    RwLock::new(Shelf { games: sorted(shelf.games), ..shelf })
});

/// Counts the changes of [`load`], for whoever keeps something made of the games.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Which games there are, as a number that changes with them.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

fn known() -> RwLockReadGuard<'static, Shelf> {
    KNOWN.read().unwrap_or_else(PoisonError::into_inner)
}

/// `known` in the catalog's order.
fn sorted(mut known: Vec<Known>) -> Vec<Known> {
    known.sort_by_key(|game| {
        let ours = ORDER.iter().position(|own| *own == game.whole.id);
        (ours.unwrap_or(ORDER.len()), if ours.is_some() { "" } else { game.whole.name })
    });
    known
}

/// Takes the games of the packages on this PC as the user has them switched now ([`load`];
/// `bsp_store::packages`), `programs` the folder of the running program. Gives the packages that are
/// on, and what did not read.
pub fn load_installed(
    paths: &AppPaths,
    programs: &Path,
    fits: Fits<'_>,
) -> (Vec<Found>, Vec<Problem>) {
    let (choices, _) = Choices::load(paths, false);
    let mut found = packages::find(paths, programs);
    found.retain(|own| own.problem.is_none());
    let works = packages::working(&found, &choices);
    let folders: Vec<PathBuf> = found.iter().map(|own| own.folder.join(GAME_FOLDER)).collect();
    let mut brought = Vec::new();
    for (own, folder) in found.iter().zip(&folders) {
        let (addon, is_ours, is_on) = (own.package.id.as_str(), own.is_ours, works(own));
        let games = own.package.setup.games.iter();
        brought.extend(games.map(|json| Package { json, addon, folder, is_ours, is_on }));
    }
    let problems = load(&brought, fits);
    let mut found: Vec<Found> = found.iter().filter(|own| works(own)).cloned().collect();
    packages::in_order(&mut found, &choices.order, |own| &own.package.id);
    for own in &mut found {
        if let Some(choice) = choices.addons.get(&own.package.id) {
            own.package.setup.contributions.retain(|own| !choice.hidden.contains(&own.id));
        }
    }
    (found, problems)
}

/// Takes the games of `packages` as they are now: each version is read when it is first seen, is on
/// or off as said, and off when its package is gone (crate doc). Of several packages of one game ours
/// counts, then one that is on. `fits` judges a version that would take the place of another. What
/// did not count is told once, and leaves the others alone.
pub fn load(packages: &[Package<'_>], fits: Fits<'_>) -> Vec<Problem> {
    let mut shelf = KNOWN.write().unwrap_or_else(PoisonError::into_inner);
    let (now, problems) = taken(shelf.clone(), packages, fits);
    let is_same = now.games.len() == shelf.games.len()
        && now
            .games
            .iter()
            .zip(&shelf.games)
            .all(|(new, old)| new.is(old) && new.is_on == old.is_on);
    *shelf = now;
    drop(shelf);
    if !is_same {
        name_words();
        GENERATION.fetch_add(1, Ordering::Release);
    }
    problems
}

fn taken(shelf: Shelf, packages: &[Package<'_>], fits: Fits<'_>) -> (Shelf, Vec<Problem>) {
    let (listed, mut read): (Vec<_>, Vec<_>) =
        shelf.games.into_iter().partition(|game| game.folder.is_none());
    // What counted so far comes first, so it is found first below.
    read.extend(shelf.aside);
    let mut packages: Vec<&Package<'_>> = packages.iter().collect();
    packages.sort_by_key(|package| (!package.is_ours, !package.is_on));
    let mut failed = Vec::new();
    let mut games: Vec<Known> = Vec::new();
    let has = |games: &[Known], id: &str| games.iter().any(|own| own.whole.id == id);
    for package in packages {
        match placed(&mut read, package, (listed.len(), fits)) {
            Ok(at) if has(&games, read[at].whole.id) => {}
            Ok(at) => games.push(Known { is_on: package.is_on, ..read[at].clone() }),
            Err(error) => failed.push((package, error)),
        }
    }
    let mut problems = Vec::new();
    let mut told = Vec::new();
    for (package, error) in failed {
        let id = id_of(package.json);
        let is_before = |own: &&Known| {
            let is_its = id.as_ref().is_none_or(|id| own.whole.id == id.as_str());
            is_its && own.addon == package.addon && own.refused.is_none()
        };
        let before = read.iter().find(is_before).filter(|own| !has(&games, own.whole.id));
        let goes_on = before.map(|own| own.whole.name);
        games.extend(before.map(|own| Known { is_on: package.is_on, ..own.clone() }));
        let own = (package.folder.to_owned(), package.version());
        if !shelf.told.contains(&own) {
            problems.push(Problem { goes_on, why: error.to_string(), folder: own.0.clone() });
        }
        told.push(own);
    }
    let mut aside = Vec::new();
    for own in read {
        if !has(&games, own.whole.id) && own.refused.is_none() {
            // Its package is gone.
            games.push(Known { is_on: false, ..own });
        } else if !games.iter().any(|game| game.is(&own)) {
            aside.push(own);
        }
    }
    let listed: Vec<_> = listed.into_iter().filter(|own| !has(&games, own.whole.id)).collect();
    games.extend(listed);
    (Shelf { games: sorted(games), aside, told }, problems)
}

/// The id of a game as its package has it (`backspin_contract::package::Setup::games`).
pub fn id_of(game: &str) -> Option<GameId> {
    let game: serde_json::Value = serde_json::from_str(game).ok()?;
    game.get("id")?.as_str().map(GameId::new)
}

/// Where the game of `package` stands in `read`, which it is put into when it is new; `others` are
/// known beside them, and `fits` judges one that would take another's place.
fn placed(
    read: &mut Vec<Known>,
    package: &Package<'_>,
    (others, fits): (usize, Fits<'_>),
) -> io::Result<usize> {
    let too_much = || io::Error::new(io::ErrorKind::FileTooLarge, "it says too much of its game");
    if package.json.len() > MOST_BYTES {
        return Err(too_much());
    }
    let description = Description::read(package.json).map_err(io::Error::other)?;
    let id = description.id();
    if !package.is_ours && ORDER.contains(&id) {
        return Err(io::Error::other(format!("`{id}` is a game Backspin knows by itself")));
    }
    let version = package.version();
    let is_its = |own: &Known| own.whole.id == id && own.addon == package.addon;
    let judged = |at: usize, refused: &Option<String>| match refused {
        Some(why) => Err(io::Error::other(why.clone())),
        None => Ok(at),
    };
    let is_it = |own: &&Known| is_its(own) && own.version == version;
    let is_here = |own: &Known| own.folder.as_deref() == Some(package.folder);
    if let Some(at) = read.iter().position(|own| is_it(&own) && is_here(own)) {
        return judged(at, &read[at].refused);
    }
    if read.len() + others >= MOST_GAMES {
        let why = "too many games and versions of them came since Backspin started: start it anew";
        return Err(io::Error::new(io::ErrorKind::QuotaExceeded, why));
    }
    if let Some(same) = read.iter().find(is_it).cloned() {
        // An update that says the same of its game, with other pictures.
        let folder = Some(package.folder.to_owned());
        read.push(Known { folder, ..same });
        return judged(read.len() - 1, &read[read.len() - 1].refused);
    }
    let is_new_version = read.iter().any(is_its);
    let mut left = MOST_BYTES;
    let whole = Game::read(package.json, package.is_ours, |folder| {
        let mut files = Vec::new();
        for file in std::fs::read_dir(package.folder.join(folder))? {
            let file = file?;
            let size = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
            left = left.checked_sub(size).ok_or_else(too_much)?;
            let name = file.file_name().to_string_lossy().into_owned();
            files.push((name, std::fs::read(file.path())?));
        }
        Ok(files)
    })?;
    let refused = fits.filter(|_| is_new_version).and_then(|fits| fits(whole).err());
    let at = read.len();
    let placed = judged(at, &refused);
    read.push(Known {
        whole,
        named: Box::leak(Box::new(whole.by_name_only())),
        is_on: true,
        addon: package.addon.to_owned(),
        folder: Some(package.folder.to_owned()),
        version,
        refused,
    });
    placed
}

/// Every game, in the catalog's order (crate doc).
pub fn games() -> Vec<&'static Game> {
    known().iter().map(Known::now).collect()
}

/// The catalog of every game, without detected ones (`GameCatalog::with_detected` adds those).
pub fn catalog() -> GameCatalog {
    GameCatalog::new(known().iter().map(|game| game.now().profile()).collect())
}

/// Hands the words of every game's kinds and modes to the model, so the English ones a clip keeps
/// are said in the language in use (`bsp_model::clip::words`), those of a game that is off too.
/// [`load`] does it; a program without packages calls it once at its start.
pub fn name_words() {
    let whole: Vec<&'static Game> = known().iter().map(|game| game.whole).collect();
    let kinds = whole.iter().flat_map(|game| game.events.iter().copied());
    bsp_model::clip::words::know_games(kinds, whole.iter().flat_map(|game| game.modes));
}

/// The game of `id`; `None` for a detected game.
pub fn by_id(id: &GameId) -> Option<&'static Game> {
    known().iter().find(|game| game.whole.id == id.as_str()).map(Known::now)
}

/// The games the add-on `addon` brings (its package's folder is named like it).
pub fn brought_by(addon: &str) -> Vec<GameId> {
    let known = known();
    let is_its = |game: &&Known| {
        let package = game.folder.as_deref().and_then(Path::parent).and_then(Path::file_name);
        package.is_some_and(|name| name == addon)
    };
    known.iter().filter(is_its).map(|game| game.whole.game_id()).collect()
}

/// The games with a push integration.
pub fn gsi_games() -> impl Iterator<Item = &'static Game> {
    games().into_iter().filter(|game| game.gsi.is_some())
}

/// The Steam app id of `game` for its art; `None` for a game Steam does not sell and for
/// detected games.
pub fn steam_app_id(game: &GameId) -> Option<u32> {
    by_id(game).and_then(|game| game.steam_app_id)
}

/// The pictures the package of a game brings.
#[derive(Clone, Debug)]
pub struct BuiltinArt {
    /// The tile's picture, the shape of Steam's store header (460 by 215).
    pub header: PathBuf,
    /// The banner's picture, about 1280 wide.
    pub hero: PathBuf,
    /// Whose pictures they are, in the words their rights' owner asks for; the game page's
    /// banner shows it behind an info sign.
    pub credit: Text,
}

/// The built-in art of `game`, shown when neither the user nor Steam has a picture of it; `None`
/// for a game that installs only through Steam, whose client keeps its pictures, for one known by
/// name only and for a detected one.
pub fn builtin_art(game: &GameId) -> Option<BuiltinArt> {
    let known = known();
    let game = known.iter().find(|own| own.whole.id == game.as_str())?;
    let (credit, folder) = game.whole.art_credit.zip(game.folder.as_ref())?;
    Some(BuiltinArt { header: folder.join("header.jpg"), hero: folder.join("hero.jpg"), credit })
}

/// What the screen rules of `game` need of its settings; `None` for a game without
/// screen rules and a detected game.
pub fn hud_needs(game: &GameId) -> Option<HudNeeds> {
    by_id(game)?.hud.as_ref().map(|hud| hud.needs)
}

#[cfg(test)]
#[path = "about_tests.rs"]
mod about_tests;

#[cfg(test)]
#[path = "events_tests.rs"]
mod events_tests;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bsp_integration::{ColourNeed, HudDef, SettingFile, StatsRoot};
    use bsp_model::time::TimeSpan;

    use super::*;

    #[test]
    fn ids_executables_and_steam_apps_are_unique_and_ids_are_slugs() {
        let mut ids = BTreeSet::new();
        let mut executables = BTreeSet::new();
        let mut apps = BTreeSet::new();
        for game in games() {
            assert!(ids.insert(game.id), "{} twice", game.id);
            let slug = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            assert!(game.id.chars().all(slug), "{} is a slug", game.id);
            for exe in game.executables {
                assert!(executables.insert(exe.to_ascii_lowercase()), "{exe} twice");
            }
            if let Some(app) = game.steam_app_id {
                assert!(apps.insert(app), "app {app} twice");
            }
        }
        let catalog = catalog();
        // The two programs THE FINALS ships since its update of 2026-11-12; the old
        // `Discovery.exe` alone left it a detected game without its profile.
        for exe in ["Discovery-d.exe", "discovery-e.exe"] {
            assert_eq!(catalog.by_executable(exe).map(|g| g.id.as_str()), Some("the-finals"));
        }
    }

    /// Every integration's art has one place: a game with pictures of its own ships two JPEGs
    /// (their start of image marker), each within our own budget of 150 KB, and a credit; any
    /// other has a Steam app; a game known by name only ships none. That each decodes is the
    /// settings' test (`ui-settings` `ui::art`), where the decoder lives.
    #[test]
    fn every_integration_not_only_on_steam_ships_built_in_art_and_no_other_game_does() {
        const BUDGET: usize = 150 * 1024;
        let jpeg = |file: &Path| {
            let bytes = std::fs::read(file).unwrap();
            bytes.starts_with(&[0xFF, 0xD8, 0xFF]) && bytes.len() <= BUDGET
        };
        for game in games() {
            let art = builtin_art(&game.game_id());
            if game.sources().is_empty() {
                assert!(art.is_none(), "{}: known by name only", game.id);
            } else if let Some(art) = art {
                assert!(jpeg(&art.header) && jpeg(&art.hero), "{}: two JPEGs", game.id);
                assert!(!art.credit.get().trim().is_empty(), "{}: a credit", game.id);
            } else {
                assert!(game.steam_app_id.is_some(), "{}: Steam-only needs its app", game.id);
            }
        }
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|error| panic!("{dir:?}: {error}"));
        let mut names: Vec<String> =
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// Every language folder of a HUD game's package (`addons/<id>/game/hud`) is one its crate
    /// names, with files the profile's loader takes, whose manifest names them all; and every
    /// package with a `hud` folder is a HUD game's.
    #[test]
    fn every_hud_folder_ships_whole() {
        let addons = crates::folder("cs2").join("../..");
        let mut with_hud = BTreeSet::new();
        for game in games() {
            let Some(hud) = game.hud.as_ref() else { continue };
            let dir = crates::folder(game.id).join("hud");
            let mut codes: Vec<&str> = hud.languages.iter().map(|language| language.code).collect();
            codes.sort_unstable();
            assert_eq!(names_in(&dir), codes, "{}: one language per folder", game.id);
            for language in hud.languages {
                let mut shipped: Vec<&str> = language.files.iter().map(|(name, _)| *name).collect();
                shipped.sort_unstable();
                assert_eq!(names_in(&dir.join(language.code)), shipped, "{}", game.id);
                let profile = bsp_detect::Profile::for_game(game, Some(language.code));
                assert!(profile.is_ok(), "{}: {profile:?}", game.id);
            }
            with_hud.insert(game.id.to_owned());
        }
        let has_hud = |name: &String| addons.join(name).join("game/hud").is_dir();
        let folders: BTreeSet<String> = names_in(&addons).into_iter().filter(has_hud).collect();
        assert_eq!(folders, with_hud, "every package with a hud folder is a HUD game's");
    }

    /// Every HUD game and only a HUD game declares what its screen rules need of its settings;
    /// a Steam manifest needs the game's Steam app, a file below `AppData\Local` one name per
    /// folder.
    #[test]
    fn every_hud_game_and_only_a_hud_game_declares_its_needs() {
        for game in games() {
            let needs = hud_needs(&GameId::new(game.id));
            assert_eq!(needs.is_some(), game.hud.is_some(), "{}", game.id);
            let Some(needs) = needs else { continue };
            let files = [needs.language.map(|s| s.file), needs.colours.setting().map(|s| s.file)];
            for file in files.into_iter().flatten() {
                match file {
                    SettingFile::SteamManifest => {
                        assert!(game.steam_app_id.is_some(), "{}: no Steam app", game.id);
                    }
                    SettingFile::LocalAppData(path) => {
                        let named = |part: &&str| !part.is_empty() && !part.contains(['/', '\\']);
                        assert!(!path.is_empty() && path.iter().all(named), "{}", game.id);
                    }
                }
            }
        }
    }

    /// A push game needs a Steam app (its payloads are routed by it), a component list and a
    /// config folder; a poll game a port and a root; a stats game a root, a folder below it, a
    /// word for its series and, with a history, a database and one statement that only reads; a
    /// log game a folder and a file name; a HUD game at least one language, its codes unique; a
    /// game with a match report a provider, a match length to hold, a host or a loopback root,
    /// and a log, since its log hands over the finished match (`bsp_integration::LogQuery`).
    #[test]
    fn every_integration_is_complete() {
        for game in games() {
            if let Some(gsi) = &game.gsi {
                assert!(game.steam_app_id.is_some(), "{}: no Steam app to route by", game.id);
                assert!(gsi.components.contains(&"provider"), "{}: the envelope", game.id);
                assert!(!gsi.config_dir.is_empty() && !gsi.install_dir.is_empty(), "{}", game.id);
            }
            if let Some(poll) = &game.poll {
                assert!(poll.port > 0 && !poll.root_pem.is_empty(), "{}", game.id);
            }
            if let Some(stats) = &game.stats {
                let named = |part: &&str| !part.is_empty() && !part.contains(['/', '\\']);
                let folders = |parts: &[&str]| !parts.is_empty() && parts.iter().all(named);
                match stats.root {
                    StatsRoot::SteamInstall(dir) => {
                        assert!(named(&dir), "{}: the install folder", game.id);
                        assert!(game.steam_app_id.is_some(), "{}: no Steam app", game.id);
                    }
                    StatsRoot::LocalLowPlayers(path) => {
                        assert!(folders(path), "{}: the players' folder", game.id);
                    }
                }
                assert!(folders(stats.folder), "{}: one name per stats folder", game.id);
                assert!(!stats.series_word.is_empty(), "{}: no word for a series", game.id);
                if let Some(history) = stats.history {
                    assert!(folders(history.database), "{}: the database", game.id);
                    let statement = history.best_earlier.trim_start();
                    let reads = statement.starts_with("SELECT ") && !statement.contains(';');
                    assert!(reads, "{}: one statement that only reads", game.id);
                }
            }
            if let Some(log) = &game.log {
                let named = |part: &&str| !part.is_empty() && !part.contains(['/', '\\']);
                assert!(!log.folder.is_empty(), "{}: the log folder", game.id);
                assert!(log.folder.iter().all(named), "{}: one name per log folder", game.id);
                assert!(named(&log.file), "{}: the log file's name", game.id);
            }
            if let Some(report) = &game.report {
                assert!(!report.provider.is_empty(), "{}: who answers", game.id);
                assert!(report.holds > TimeSpan::ZERO, "{}: no match length", game.id);
                assert!(!report.anchor_lag.is_negative(), "{}: the anchor's lag", game.id);
                let reaches = !report.hosts.is_empty() || report.loopback_root.is_some();
                assert!(reaches, "{}: a report that asks nobody", game.id);
                assert!(game.log.is_some(), "{}: no source hands the match over", game.id);
            }
            if let Some(hud) = &game.hud {
                let codes: BTreeSet<&str> = hud.languages.iter().map(|l| l.code).collect();
                assert!(!codes.is_empty(), "{}: no language", game.id);
                assert_eq!(codes.len(), hud.languages.len(), "{}: a language twice", game.id);
            }
            let keys: BTreeSet<&str> = game.modes.iter().map(|mode| mode.key).collect();
            assert_eq!(keys.len(), game.modes.len(), "{}: a mode twice", game.id);
        }
    }

    /// Every host a game's match report may reach past this machine, per game (rule
    /// `desktop`, Network): the one table of them. A game's `ReportDef::hosts` must equal its
    /// row, so a new host is a line here, read in review next to `docs/games.md`.
    const REPORT_HOSTS: &[(&str, &[&str])] = &[(
        "valorant",
        &[
            "pd.na.a.pvp.net",
            "pd.pbe.a.pvp.net",
            "pd.eu.a.pvp.net",
            "pd.ap.a.pvp.net",
            "pd.kr.a.pvp.net",
        ],
    )];

    #[test]
    fn every_report_host_is_in_the_one_table_and_a_lowercase_dns_name() {
        let declared: Vec<(&str, &[&str])> = games()
            .iter()
            .filter_map(|game| Some((game.id, game.report.as_ref()?.hosts)))
            .filter(|(_, hosts)| !hosts.is_empty())
            .collect();
        assert_eq!(declared, REPORT_HOSTS, "a report's hosts and the table differ");
        let label = |label: &str| {
            let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            !label.is_empty()
                && label.chars().all(plain)
                && !label.starts_with('-')
                && !label.ends_with('-')
        };
        let named = |host: &str| {
            let tld = host.rsplit('.').next().unwrap_or_default();
            host.contains('.') && tld.chars().any(|c| c.is_ascii_lowercase())
        };
        let dns_name = |host: &str| host.len() <= 253 && named(host) && host.split('.').all(label);
        for (game, hosts) in REPORT_HOSTS {
            for host in *hosts {
                assert!(dns_name(host), "{game}: `{host}` is no lowercase DNS name");
            }
        }
    }

    /// What the tests take a game through: all it says comes back.
    #[test]
    fn every_game_says_in_its_package_what_its_crate_declares() {
        for game in games().into_iter().filter(|game| !game.sources().is_empty()) {
            let whole = crates::whole(&game.game_id()).unwrap();
            assert_eq!(game.to_json().unwrap(), whole.to_json().unwrap(), "{}", game.id);
            let about = |game: &Game| format!("{:?}", (game.events, game.modes, game.about));
            assert_eq!(about(game), about(whole), "{}", game.id);
        }
    }

    fn package<'a>(json: &'a str, folder: &'a Path, is_on: bool) -> Package<'a> {
        Package { json, addon: folder.to_str().unwrap(), folder, is_ours: true, is_on }
    }

    /// [`super::taken`] without a check of the rules.
    fn taken(shelf: Shelf, packages: &[Package<'_>]) -> (Shelf, Vec<Problem>) {
        super::taken(shelf, packages, None)
    }

    /// A game is known by its name while its add-on is off or gone, with its integration while it
    /// is on, and always at the same place in memory.
    #[test]
    fn a_game_follows_its_add_on_and_is_read_once() {
        let ours = crates::whole(&GameId::new("the-finals")).unwrap().to_json().unwrap();
        let folder = crates::folder("the-finals");
        let on = package(&ours, &folder, true);
        let named = Game::listed("aaa", "A game", &["a.exe"], None).to_json().unwrap();
        let nowhere = Path::new("nowhere");
        let theirs = Package { is_ours: false, ..package(&named, nowhere, true) };
        let (shelf, problems) = taken(Shelf::default(), &[theirs, on]);
        assert_eq!(problems, []);
        assert_eq!(ids(&shelf), ["the-finals", "aaa"]);
        let first = shelf.games[0].now();
        assert!(first.hud.is_some() && first.name == "THE FINALS");

        let (shelf, _) = taken(shelf, &[Package { is_on: false, ..on }]);
        let now = shelf.games[0].now();
        assert!(now.sources().is_empty() && now.name == "THE FINALS");
        assert!(!shelf.games[1].is_on, "its package is gone");
        let (shelf, _) = taken(shelf, &[on]);
        assert!(std::ptr::eq(shelf.games[0].now(), first), "read once");
    }

    fn ids(shelf: &Shelf) -> Vec<&'static str> {
        shelf.games.iter().map(|game| game.whole.id).collect()
    }

    /// Whatever its name and its place in the list, a stranger's package takes no game Backspin
    /// ships or lists, and one that is off keeps no id from another stranger's.
    #[test]
    fn a_stranger_takes_no_game_of_ours_and_reserves_nothing() {
        let ours = crates::whole(&GameId::new("cs2")).unwrap().to_json().unwrap();
        let folder = crates::folder("cs2");
        let mine = |id, name| Game::listed(id, name, &["x.exe"], None).to_json().unwrap();
        let theirs = |json, folder, is_on| {
            let folder = Path::new(folder);
            Package { is_ours: false, ..package(json, folder, is_on) }
        };
        let listed = LISTED.iter().map(|game| Known::listed(game)).collect();
        let shelf = Shelf { games: listed, ..Shelf::default() };
        let (fake, fortnite) = (mine("cs2", "AAA"), mine("fortnite", "AAA"));
        for is_on in [true, false] {
            let list = [
                theirs(&fake, "aaa", is_on),
                theirs(&fortnite, "aab", is_on),
                package(&ours, &folder, true),
            ];
            let (shelf, problems) = taken(shelf.clone(), &list);
            assert_eq!(problems.len(), 2, "{problems:?}");
            let named = |id| shelf.games.iter().find(|own| own.whole.id == id).unwrap().now();
            assert!(named("cs2").gsi.is_some() && named("fortnite").name == "Fortnite");
            let (shelf, _) = taken(shelf.clone(), &list[..2]);
            assert!(shelf.games.iter().all(|own| own.whole.name != "AAA"), "ours gone or not");
        }

        let (one, other) = (mine("their-game", "One"), mine("their-game", "Other"));
        let name = |shelf: &Shelf| shelf.games.last().unwrap().now().name;
        let (shelf, _) = taken(shelf, &[theirs(&one, "a", false)]);
        assert_eq!(name(&shelf), "One", "its clips keep its name");
        let (shelf, _) = taken(shelf, &[theirs(&one, "a", false), theirs(&other, "b", true)]);
        assert_eq!(name(&shelf), "Other");
        let (shelf, _) = taken(shelf, &[theirs(&one, "a", true), theirs(&other, "b", false)]);
        assert_eq!(name(&shelf), "One");
        assert_eq!((shelf.aside.len(), ids(&shelf).len()), (1, LISTED.len() + 1));
    }

    /// Only our games make Backspin open something (`bsp_integration::Description`): a stranger's
    /// with such a source is refused, one with screen rules is not.
    #[test]
    fn a_strangers_game_has_nothing_opened_for_it() {
        let theirs = |id: &str, change: &dyn Fn(&mut Game)| {
            let whole = crates::whole(&GameId::new(id)).unwrap();
            let mut game = Game { id: "their-game", ..*whole };
            change(&mut game);
            let (json, folder) = (game.to_json().unwrap(), crates::folder(id));
            let theirs = Package { is_ours: false, ..package(&json, &folder, true) };
            taken(Shelf::default(), &[theirs])
        };
        for id in ["valorant", "cs2", "league-of-legends", "kovaaks", "the-finals"] {
            let (shelf, problems) = theirs(id, &|_| {});
            assert!(
                shelf.games.is_empty() && problems[0].why.contains("come with Backspin"),
                "{id}"
            );
        }
        let without = |game: &mut Game| {
            let needs = HudNeeds { language: None, colours: ColourNeed::Any };
            game.hud = game.hud.map(|hud| HudDef { needs, ..hud });
        };
        let (shelf, problems) = theirs("the-finals", &without);
        assert_eq!((shelf.games.len(), problems.len()), (1, 0), "{problems:?}");
    }

    /// What does not read says so and leaves the others alone: broken text, HUD files that are
    /// not there, one game too many.
    #[test]
    fn a_package_that_does_not_read_is_named_and_the_others_count() {
        let ours = crates::whole(&GameId::new("the-finals")).unwrap().to_json().unwrap();
        let named = Game::listed("aaa", "A game", &["a.exe"], None).to_json().unwrap();
        let list = [
            package("{", Path::new("broken"), true),
            package(&ours, Path::new("without-files"), true),
            package(&named, Path::new("fine"), true),
        ];
        let (shelf, problems) = taken(Shelf::default(), &list);
        assert_eq!(shelf.games.len(), 1);
        let folders: Vec<_> = problems.iter().map(|own| own.folder.as_os_str()).collect();
        assert_eq!(folders, ["broken", "without-files"]);
        assert!(problems.iter().all(|own| own.goes_on.is_none()));
        let (mut shelf, problems) = taken(shelf, &list);
        assert_eq!((shelf.games.len(), problems.len()), (1, 0), "said once");

        let other = shelf.games[0].clone();
        shelf.aside.resize(MOST_GAMES - 1, other);
        let one_more = Game::listed("bbb", "B", &[], None).to_json().unwrap();
        let (shelf, problems) = taken(shelf, &[package(&one_more, Path::new("more"), true)]);
        assert_eq!((ids(&shelf).len(), problems.len()), (1, 1));
    }

    /// A folder of its own with the screen rules of `game`, gone with it.
    struct Copied(PathBuf);

    impl Copied {
        fn new(name: &str, game: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("bsp-games-{}-{name}", std::process::id()));
            let from = crates::folder(game).join("hud");
            for language in names_in(&from) {
                let to = folder.join("hud").join(&language);
                std::fs::create_dir_all(&to).unwrap();
                for file in names_in(&from.join(&language)) {
                    std::fs::copy(from.join(&language).join(&file), to.join(&file)).unwrap();
                }
            }
            Self(folder)
        }

        /// Other rules: another manifest, as an update brings with every changed file.
        fn change(&self, times: usize) {
            for language in names_in(&self.0.join("hud")) {
                let file = self.0.join("hud").join(language).join("manifest.json");
                let text = std::fs::read_to_string(&file).unwrap();
                std::fs::write(&file, text.trim_end().to_owned() + &" ".repeat(times)).unwrap();
            }
        }
    }

    impl Drop for Copied {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    /// Regression: a package that was replaced counted only when the program started anew. New facts
    /// count, and so do new screen rules under the same facts; the ones before stay where they are,
    /// also for the way back.
    #[test]
    fn a_new_version_of_a_game_takes_the_place_of_the_one_before() {
        let whole = crates::whole(&GameId::new("the-finals")).unwrap();
        let copied = Copied::new("versions", "the-finals");
        let (first, fewer) =
            (whole.to_json().unwrap(), Game { events: &whole.events[..1], ..*whole });
        let fewer = fewer.to_json().unwrap();
        let (shelf, _) = taken(Shelf::default(), &[package(&first, &copied.0, true)]);
        let old = shelf.games[0].now();

        let (shelf, problems) = taken(shelf, &[package(&fewer, &copied.0, true)]);
        assert_eq!((ids(&shelf), problems), (vec!["the-finals"], vec![]));
        assert_eq!((shelf.games[0].now().events.len(), old.events.len()), (1, whole.events.len()));
        let (shelf, _) = taken(shelf, &[package(&first, &copied.0, true)]);
        assert!(std::ptr::eq(shelf.games[0].now(), old), "the way back reads nothing");

        copied.change(1);
        let (shelf, _) = taken(shelf, &[package(&first, &copied.0, true)]);
        let ruled = shelf.games[0].now();
        assert!(!std::ptr::eq(ruled, old) && ruled.events.len() == old.events.len());
        let (shelf, _) = taken(shelf, &[package(&first, &copied.0, false)]);
        assert!(!shelf.games[0].is_on && shelf.games[0].now().hud.is_none());
        assert_eq!(shelf.aside.len(), 2, "every version once");
        let (shelf, _) = taken(shelf, &[]);
        assert_eq!((shelf.games.len(), shelf.aside.len()), (1, 2), "gone, and known by its name");
        assert!(std::ptr::eq(shelf.games[0].whole, ruled));
    }

    /// An update of an add-on lies in a folder of its own: its rules count, or those that came with
    /// Backspin go on, and its pictures count also when it says the same of its game.
    #[test]
    fn an_update_in_another_folder_is_another_version_of_the_same_game() {
        let whole = crates::whole(&GameId::new("the-finals")).unwrap();
        let [shipped, update] = ["shipped", "update"].map(|own| Copied::new(own, "the-finals"));
        let json = whole.to_json().unwrap();
        let of = |own: &'static str, folder| Package { addon: own, ..package(&json, folder, true) };
        let (first, second) = (of("the-finals", &*shipped.0), of("the-finals", &*update.0));
        let (shelf, _) = taken(Shelf::default(), &[first]);
        let old = shelf.games[0].now();
        let folder = |shelf: &Shelf| shelf.games[0].folder.clone().unwrap();

        let (shelf, _) = taken(shelf, &[second]);
        assert_eq!((folder(&shelf), shelf.games.len()), (update.0.clone(), 1));
        assert!(std::ptr::eq(shelf.games[0].now(), old), "it is not read twice");
        let (shelf, _) = taken(shelf, &[first]);
        assert_eq!((folder(&shelf), shelf.aside.len()), (shipped.0.clone(), 1));

        update.change(1);
        let refuses = |_: &'static Game| Err("no such mask".to_owned());
        let (shelf, problems) = super::taken(shelf, &[second], Some(&refuses));
        assert_eq!(problems[0].goes_on, Some("THE FINALS"));
        assert!(std::ptr::eq(shelf.games[0].now(), old));
        update.change(2);
        let (shelf, problems) = taken(shelf, &[second]);
        assert!(problems.is_empty() && !std::ptr::eq(shelf.games[0].now(), old));
        assert_eq!(folder(&shelf), update.0);
    }

    /// Rules that do not load, a package that does not read and one version too many leave the game
    /// as it was, and each is told once.
    #[test]
    fn a_new_version_that_cannot_count_leaves_the_one_before_at_work() {
        let whole = crates::whole(&GameId::new("the-finals")).unwrap();
        let copied = Copied::new("refused", "the-finals");
        let json = whole.to_json().unwrap();
        let own = [package(&json, &copied.0, true)];
        let asked = std::cell::Cell::new(0);
        let refuses = |_: &'static Game| {
            asked.set(asked.get() + 1);
            Err("no such mask".to_owned())
        };
        let (shelf, problems) = super::taken(Shelf::default(), &own, Some(&refuses));
        assert_eq!((problems.len(), asked.get()), (0, 0), "there is nothing to go on with");
        let old = shelf.games[0].now();
        let told = |problems: Vec<Problem>| -> Vec<_> {
            problems.into_iter().map(|own| (own.goes_on, own.why)).collect()
        };

        copied.change(1);
        let (shelf, problems) = super::taken(shelf, &own, Some(&refuses));
        assert_eq!(told(problems), [(Some("THE FINALS"), "no such mask".to_owned())]);
        assert!(shelf.games.len() == 1 && std::ptr::eq(shelf.games[0].now(), old));
        let (shelf, problems) = super::taken(shelf, &own, Some(&refuses));
        assert_eq!((problems.len(), asked.get()), (0, 1), "neither told nor read again");

        let (shelf, problems) = taken(shelf, &[package("{", &copied.0, false)]);
        assert_eq!(told(problems)[0].0, Some("THE FINALS"));
        assert!(std::ptr::eq(shelf.games[0].whole, old) && !shelf.games[0].is_on);
        let (mut shelf, _) = taken(shelf, &[]);
        assert!(std::ptr::eq(shelf.games[0].whole, old), "what was refused never counts");

        shelf.aside.resize(MOST_GAMES - 1, shelf.games[0].clone());
        copied.change(2);
        let (shelf, problems) = taken(shelf, &own);
        assert_eq!(told(problems)[0].0, Some("THE FINALS"));
        assert!(std::ptr::eq(shelf.games[0].now(), old));
    }
}
