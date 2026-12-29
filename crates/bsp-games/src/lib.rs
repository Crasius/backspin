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
//! - **Once per process, never freed.** An event names its kind by a reference
//!   (`bsp_model::event::EventKind`), so what a package says is read once and stays: a game is
//!   read when it is first seen, and a package that was replaced counts from the next start.
//!   Bound: [`MOST_GAMES`] games of at most [`MOST_BYTES`] each; the pictures are not among it
//!   ([`builtin_art`] says where they lie).
//! - **A game from elsewhere brings its screen rules only.** The recorder opens files, ports and
//!   connections for the sources of our games alone: a game that is not ours and names such a
//!   source is refused ([`Package::is_ours`]), because no permission the user sees says so. Its
//!   add-on's own code reads the folders and reaches the hosts the user allowed it.
//! - **Adding a game.** A game with an integration: a crate `crates/game-<id>` exporting a
//!   `GAME` (`bsp_integration::Game`), a package `addons/<id>`, one line in [`ORDER`] and one in
//!   module `crates`. Its `GAME` says what each source delivers and which HUD elements its screen
//!   rules read (`bsp_integration::SourceAbout`, `HudElement`). A game known by name only: one
//!   line in [`LISTED`]. The engine, the settings and the status pages follow from the `Game`
//!   alone; the tests below hold every game to the contract, those of `events_tests.rs` its event
//!   declarations to their rules and those of `about_tests.rs` what it says of its sources to its
//!   data.
//! - **The order** ([`ORDER`]) is the catalog's: the settings list the games in it, and an
//!   executable of two games resolves to the first. A game from elsewhere comes after ours.
//! - **Executable names and Steam app ids** of the games known by name: `docs/games.md`, with
//!   their sources; a game Steam does not sell (League of Legends, Fortnite, Escape from
//!   Tarkov) has none and shows its name on a plain tile. The Steam ids of PUBG, Rainbow Six
//!   Siege, Marvel Rivals and Rocket League are those of their store pages,
//!   each with a folder of that id in a Steam library cache; Rainbow Six Siege's is not tested.

#[cfg(feature = "from-crates")]
pub mod crates;
mod needs;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, PoisonError, RwLock, RwLockReadGuard};

use bsp_i18n::Text;
use bsp_integration::{Game, HudNeeds};
use bsp_model::game::{GameCatalog, GameId};
use bsp_store::AppPaths;
use bsp_store::packages::{self, Choices, Found};
use serde::Deserialize;
use serde::de::IgnoredAny;

pub use self::needs::Needs;

/// The folder of a package with its game's HUD files and pictures.
pub const GAME_FOLDER: &str = "game";
/// The most games one process knows (our own number; crate doc, Once per process).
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
    /// The package's folder `game`, with the HUD files and the pictures.
    pub folder: &'a Path,
    /// Whether it came with Backspin (crate doc, A game from elsewhere).
    pub is_ours: bool,
    /// Whether the user has the add-on on.
    pub is_on: bool,
}

/// A game this process knows.
#[derive(Clone, Debug)]
struct Known {
    /// With its integration, if it has one.
    whole: &'static Game,
    /// As it is while its add-on is off.
    named: &'static Game,
    is_on: bool,
    folder: Option<PathBuf>,
}

impl Known {
    const fn now(&self) -> &'static Game {
        if self.is_on { self.whole } else { self.named }
    }
}

/// Every game, in the catalog's order. Only [`load`] writes it.
static KNOWN: LazyLock<RwLock<Vec<Known>>> = LazyLock::new(|| {
    let listed =
        LISTED.iter().map(|game| Known { whole: game, named: game, is_on: true, folder: None });
    let known: Vec<Known> = listed.collect();
    #[cfg(feature = "from-crates")]
    let known = crates::with_shipped(known);
    RwLock::new(sorted(known))
});

/// Counts the changes of [`load`], for whoever keeps something made of the games.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Which games there are, as a number that changes with them.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

fn known() -> RwLockReadGuard<'static, Vec<Known>> {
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
pub fn load_installed(paths: &AppPaths, programs: &Path) -> (Vec<Found>, Vec<String>) {
    let (choices, _) = Choices::load(paths, false);
    let mut found = packages::find(paths, programs);
    found.retain(|own| own.problem.is_none());
    let is_on = |own: &Found| choices.is_on(own);
    let folders: Vec<PathBuf> = found.iter().map(|own| own.folder.join(GAME_FOLDER)).collect();
    let mut brought = Vec::new();
    for (own, folder) in found.iter().zip(&folders) {
        let (is_ours, is_on) = (own.is_ours, is_on(own));
        let games = own.package.setup.games.iter();
        brought.extend(games.map(|json| Package { json, folder, is_ours, is_on }));
    }
    let problems = load(&brought);
    found.retain(is_on);
    (found, problems)
}

/// Takes the games of `packages` as they are now: each is read when it is first seen, is on or off
/// as said, and off when its package is gone (crate doc). Of two packages of one game the first
/// counts. What did not read is said in words for the log, and leaves the others alone.
pub fn load(packages: &[Package<'_>]) -> Vec<String> {
    let mut known = KNOWN.write().unwrap_or_else(PoisonError::into_inner);
    let (now, problems) = taken(known.clone(), packages);
    let is_same = now.len() == known.len()
        && now.iter().zip(known.iter()).all(|(new, old)| std::ptr::eq(new.now(), old.now()));
    *known = now;
    drop(known);
    if !is_same {
        name_words();
        GENERATION.fetch_add(1, Ordering::Release);
    }
    problems
}

fn taken(mut known: Vec<Known>, packages: &[Package<'_>]) -> (Vec<Known>, Vec<String>) {
    let mut problems = Vec::new();
    let mut on: Vec<(&'static str, bool)> = Vec::new();
    for package in packages {
        match read(&mut known, package) {
            Ok(id) if on.iter().any(|(own, _)| *own == id) => {}
            Ok(id) => on.push((id, package.is_on)),
            Err(error) => problems.push(format!("{}: {error}", package.folder.display())),
        }
    }
    for game in known.iter_mut().filter(|game| game.folder.is_some()) {
        game.is_on = on.iter().any(|(own, is_on)| *own == game.whole.id && *is_on);
    }
    (sorted(known), problems)
}

/// The id of a game as its package has it (`backspin_contract::package::Setup::games`).
pub fn id_of(game: &str) -> Option<GameId> {
    let game: serde_json::Value = serde_json::from_str(game).ok()?;
    game.get("id")?.as_str().map(GameId::new)
}

/// The id of the game of `package`, which is read into `known` when it is new.
fn read(known: &mut Vec<Known>, package: &Package<'_>) -> io::Result<&'static str> {
    /// The game's id and the sources the recorder opens something for.
    #[derive(Deserialize)]
    struct Named {
        id: String,
        gsi: Option<IgnoredAny>,
        poll: Option<IgnoredAny>,
        stats: Option<IgnoredAny>,
        log: Option<IgnoredAny>,
        report: Option<IgnoredAny>,
    }
    let too_much = || io::Error::new(io::ErrorKind::FileTooLarge, "it says too much of its game");
    if package.json.len() > MOST_BYTES {
        return Err(too_much());
    }
    let Named { id, gsi, poll, stats, log, report } = serde_json::from_str(package.json)?;
    if !package.is_ours && [gsi, poll, stats, log, report].iter().any(Option::is_some) {
        let why = "only a game that comes with Backspin may have gsi, poll, stats, log or report";
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, why));
    }
    let there = known.iter().position(|game| game.whole.id == id);
    match there {
        Some(at) if known[at].folder.is_some() => return Ok(known[at].whole.id),
        None if known.len() >= MOST_GAMES => {
            return Err(io::Error::new(io::ErrorKind::QuotaExceeded, "there are too many games"));
        }
        _ => {}
    }
    let mut left = MOST_BYTES;
    let whole = Game::read(package.json, |folder| {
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
    if let Some(at) = there {
        known.remove(at);
    }
    let named = Box::leak(Box::new(whole.by_name_only()));
    known.push(Known { whole, named, is_on: true, folder: Some(package.folder.to_owned()) });
    Ok(whole.id)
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

    use bsp_integration::{SettingFile, StatsRoot};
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

    /// A Steam manifest needs the game's Steam app, a file below `AppData\Local` one name per
    /// folder.
    #[test]
    fn every_hud_game_keeps_its_settings_where_they_can_be_read() {
        for game in games() {
            let Some(needs) = hud_needs(&GameId::new(game.id)) else { continue };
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

    const fn package<'a>(json: &'a str, folder: &'a Path, is_on: bool) -> Package<'a> {
        Package { json, folder, is_ours: true, is_on }
    }

    /// A game is known by its name while its add-on is off or gone, with its integration while it
    /// is on, and always at the same place in memory; a stranger's package comes last and does
    /// not take a shipped game's place.
    #[test]
    fn a_game_follows_its_add_on_and_is_read_once() {
        let ours = crates::whole(&GameId::new("the-finals")).unwrap().to_json().unwrap();
        let folder = crates::folder("the-finals");
        let on = package(&ours, &folder, true);
        let named = Game::listed("aaa", "A game", &["a.exe"], None).to_json().unwrap();
        let fake = Game::listed("the-finals", "Not it", &["b.exe"], None).to_json().unwrap();
        let nowhere = Path::new("nowhere");
        let list = [on, package(&named, nowhere, true), package(&fake, nowhere, true)];
        let (known, problems) = taken(Vec::new(), &list);
        assert_eq!(problems, Vec::<String>::new());
        let ids: Vec<&str> = known.iter().map(|game| game.whole.id).collect();
        assert_eq!(ids, ["the-finals", "aaa"]);
        let first = known[0].now();
        assert!(first.hud.is_some() && first.name == "THE FINALS");

        let (known, _) = taken(known, &[Package { is_on: false, ..on }]);
        assert!(known[0].now().sources().is_empty() && known[0].now().name == "THE FINALS");
        assert!(!known[1].is_on, "its package is gone");
        let (known, _) = taken(known, &[on]);
        assert!(std::ptr::eq(known[0].now(), first), "read once");
    }

    /// What the recorder would read or ask for a game stands in no permission, so only ours may
    /// have it: a stranger's game with such a source is refused, one with screen rules is not.
    #[test]
    fn a_strangers_game_has_nothing_opened_for_it() {
        let theirs = |id| {
            let json = crates::whole(&GameId::new(id)).unwrap().to_json().unwrap();
            let folder = crates::folder(id);
            taken(Vec::new(), &[Package { is_ours: false, ..package(&json, &folder, true) }])
        };
        for id in ["valorant", "cs2", "league-of-legends", "kovaaks"] {
            let (known, problems) = theirs(id);
            assert!(known.is_empty() && problems[0].contains("comes with Backspin"), "{id}");
        }
        let (known, problems) = theirs("the-finals");
        assert_eq!((known.len(), problems.len()), (1, 0));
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
        let (mut known, problems) = taken(Vec::new(), &list);
        assert_eq!(known.len(), 1);
        assert!(problems[0].starts_with("broken") && problems[1].starts_with("without-files"));

        let other = known[0].clone();
        known.resize(MOST_GAMES, other);
        let one_more = Game::listed("bbb", "B", &[], None).to_json().unwrap();
        let (known, problems) = taken(known, &[package(&one_more, Path::new("more"), true)]);
        assert_eq!((known.len(), problems.len()), (MOST_GAMES, 1));
    }
}
