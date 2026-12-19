//! Every game the app knows: the games with an integration, each from its crate
//! (`crates/game-<id>`), and the games known by name only, listed here. The recorder, the app and
//! the tools ask this crate; none of them names a game crate (repo-lint RL005: only this crate
//! may depend on a `game-*` crate).
//!
//! - **Adding a game.** A game with an integration: a crate `crates/game-<id>` exporting a
//!   `GAME` (`bsp_integration::Game`), its row in the direction table of repo-lint and in rule
//!   `rust`, one line in [`GAMES`] and one in `ART`: whether it is Steam-only or ships its own
//!   art (`ART_HEADER` and `ART_HERO` from its `art/` folder and its `ART_CREDIT`,
//!   [`builtin_art`]); a HUD game one line in `HUD_NEEDS`: its `HUD_NEEDS`, what its screen rules
//!   need of the game's language and colour mode and where it keeps them ([`hud_needs`]).
//!   Its `GAME` says what each source delivers and which HUD elements its screen rules
//!   read (`bsp_integration::SourceAbout`, `HudElement`). A game
//!   known by name only: one line in [`GAMES`]. The engine, the settings and the status pages
//!   follow from the `Game` alone; the tests below hold
//!   every game to the contract, those of `events_tests.rs` its event declarations to their
//!   rules and those of `about_tests.rs` what it says of its sources to its data.
//! - **The order** of [`GAMES`] is the catalog's: the settings list the games in it, and an
//!   executable of two games resolves to the first.
//! - **Executable names and Steam app ids** of the games known by name: `docs/games.md`, with
//!   their sources; a game Steam does not sell (League of Legends, Fortnite, Escape from
//!   Tarkov) has none and shows its name on a plain tile. The Steam ids of PUBG, Rainbow Six
//!   Siege, Marvel Rivals and Rocket League are those of their store pages,
//!   each with a folder of that id in a Steam library cache; Rainbow Six Siege's is not tested.

use bsp_integration::{Game, HudNeeds};
use bsp_model::game::{GameCatalog, GameId};

/// Every game, in the catalog's order (crate doc).
pub static GAMES: &[&Game] = &[
    &game_cs2::GAME,
    &game_the_finals::GAME,
    &game_battlefield_6::GAME,
    &game_valorant::GAME,
    &game_apex_legends::GAME,
    &Game::listed("fortnite", "Fortnite", &["FortniteClient-Win64-Shipping.exe"], None),
    &game_overwatch::GAME,
    &game_league::GAME,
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
    &game_deadlock::GAME,
    &game_dota2::GAME,
    &game_kovaaks::GAME,
    &game_aimlab::GAME,
    &Game::listed("escape-from-tarkov", "Escape from Tarkov", &["EscapeFromTarkov.exe"], None),
];

/// The catalog of every game, without detected ones (`GameCatalog::with_detected` adds those).
pub fn catalog() -> GameCatalog {
    GameCatalog::new(GAMES.iter().map(|game| game.profile()).collect())
}

/// The game of `id`; `None` for a detected game.
pub fn by_id(id: &GameId) -> Option<&'static Game> {
    GAMES.iter().copied().find(|game| game.id == id.as_str())
}

/// The game with a push integration whose payloads carry `app_id` as `provider.appid`.
pub fn by_gsi_app_id(app_id: i64) -> Option<&'static Game> {
    let pushes = |game: &&Game| game.gsi.is_some();
    GAMES
        .iter()
        .copied()
        .filter(pushes)
        .find(|game| game.steam_app_id.map(i64::from) == Some(app_id))
}

/// The games with a push integration.
pub fn gsi_games() -> impl Iterator<Item = &'static Game> {
    GAMES.iter().copied().filter(|game| game.gsi.is_some())
}

/// The Steam app id of `game` for its art; `None` for a game Steam does not sell and for
/// detected games.
pub fn steam_app_id(game: &GameId) -> Option<u32> {
    by_id(game).and_then(|game| game.steam_app_id)
}

/// The pictures a game with an integration ships in its crate (`crates/game-<id>/art/`),
/// each a JPEG.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinArt {
    /// The tile's picture, the shape of Steam's store header (460 by 215).
    pub header: &'static [u8],
    /// The banner's picture, about 1280 wide.
    pub hero: &'static [u8],
    /// Whose pictures they are, in the words their rights' owner asks for; the game page's
    /// banner shows it behind an info sign.
    pub credit: &'static str,
}

/// Where an integration's pictures come from when the user chose none.
#[derive(Clone, Copy, Debug)]
enum Art {
    /// It installs only through Steam, so the Steam client keeps its pictures.
    SteamOnly,
    /// It also installs without Steam, where no Steam picture exists: it ships its own.
    Shipped(BuiltinArt),
}

/// Every integration's art, by its game's id.
static ART: &[(&str, Art)] = &[
    (game_cs2::GAME.id, Art::SteamOnly),
    (game_the_finals::GAME.id, Art::SteamOnly),
    (game_deadlock::GAME.id, Art::SteamOnly),
    // Steam or the EA app.
    (
        game_battlefield_6::GAME.id,
        Art::Shipped(BuiltinArt {
            header: game_battlefield_6::ART_HEADER,
            hero: game_battlefield_6::ART_HERO,
            credit: game_battlefield_6::ART_CREDIT,
        }),
    ),
    // Riot's own client only.
    (
        game_valorant::GAME.id,
        Art::Shipped(BuiltinArt {
            header: game_valorant::ART_HEADER,
            hero: game_valorant::ART_HERO,
            credit: game_valorant::ART_CREDIT,
        }),
    ),
    // Riot's own client only.
    (
        game_league::GAME.id,
        Art::Shipped(BuiltinArt {
            header: game_league::ART_HEADER,
            hero: game_league::ART_HERO,
            credit: game_league::ART_CREDIT,
        }),
    ),
    // Steam or Battle.net.
    (
        game_overwatch::GAME.id,
        Art::Shipped(BuiltinArt {
            header: game_overwatch::ART_HEADER,
            hero: game_overwatch::ART_HERO,
            credit: game_overwatch::ART_CREDIT,
        }),
    ),
    // Steam or the EA app.
    (
        game_apex_legends::GAME.id,
        Art::Shipped(BuiltinArt {
            header: game_apex_legends::ART_HEADER,
            hero: game_apex_legends::ART_HERO,
            credit: game_apex_legends::ART_CREDIT,
        }),
    ),
    (game_dota2::GAME.id, Art::SteamOnly),
    (game_kovaaks::GAME.id, Art::SteamOnly),
    (game_aimlab::GAME.id, Art::SteamOnly),
];

/// The built-in art of `game`, shown when neither the user nor Steam has a picture of
/// it; `None` for a Steam-only integration, a game known by name only and a detected game.
pub fn builtin_art(game: &GameId) -> Option<BuiltinArt> {
    match ART.iter().find(|(id, _)| *id == game.as_str())?.1 {
        Art::SteamOnly => None,
        Art::Shipped(art) => Some(art),
    }
}

/// What each HUD game's screen rules need of its settings (crate doc, Adding a game), by its
/// game's id.
static HUD_NEEDS: &[(&str, HudNeeds)] = &[
    (game_the_finals::GAME.id, game_the_finals::HUD_NEEDS),
    (game_battlefield_6::GAME.id, game_battlefield_6::HUD_NEEDS),
    (game_deadlock::GAME.id, game_deadlock::HUD_NEEDS),
    (game_overwatch::GAME.id, game_overwatch::HUD_NEEDS),
    (game_valorant::GAME.id, game_valorant::HUD_NEEDS),
    (game_apex_legends::GAME.id, game_apex_legends::HUD_NEEDS),
];

/// What the screen rules of `game` need of its settings; `None` for a game without
/// screen rules and a detected game.
pub fn hud_needs(game: &GameId) -> Option<HudNeeds> {
    HUD_NEEDS.iter().find(|(id, _)| *id == game.as_str()).map(|(_, needs)| *needs)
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

    use bsp_detect::profile::Profile;
    use bsp_integration::{SettingFile, StatsRoot};
    use bsp_model::game::GameSource;
    use bsp_model::time::TimeSpan;

    use super::*;

    #[test]
    fn ids_executables_and_steam_apps_are_unique_and_ids_are_slugs() {
        let mut ids = BTreeSet::new();
        let mut executables = BTreeSet::new();
        let mut apps = BTreeSet::new();
        for game in GAMES {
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
        assert_eq!(catalog.by_executable("CS2.EXE").map(|g| g.id.as_str()), Some("cs2"));
        // The two programs THE FINALS ships since its update of 2026-11-12; the old
        // `Discovery.exe` alone left it a detected game without its profile.
        for exe in ["Discovery-d.exe", "discovery-e.exe"] {
            assert_eq!(catalog.by_executable(exe).map(|g| g.id.as_str()), Some("the-finals"));
        }
        let overwatch = catalog.by_executable("Overwatch.exe").map(|g| g.id.as_str());
        assert_eq!(overwatch, Some("overwatch"), "the name kept from its listed days");
        for exe in ["r5apex.exe", "R5Apex_DX12.exe"] {
            let apex = catalog.by_executable(exe).map(|g| g.id.as_str());
            assert_eq!(apex, Some("apex-legends"), "the name kept from its listed days");
        }
        assert_eq!(catalog.games().len(), GAMES.len());
        assert_eq!(steam_app_id(&GameId::new("cs2")), Some(730));
        assert_eq!(steam_app_id(&GameId::new("valorant")), None);
        assert_eq!(steam_app_id(&GameId::new("league-of-legends")), None);
    }

    /// Every integration says where its art comes from: a Steam-only one has a Steam app and
    /// ships none, any other ships two JPEGs (their start of image marker), each within our own
    /// budget of 150 KB, and a credit; a game known by name only ships none. That each decodes is the settings'
    /// test (`ui-settings` `ui::art`), where the decoder lives.
    #[test]
    fn every_integration_not_only_on_steam_ships_built_in_art_and_no_other_game_does() {
        const BUDGET: usize = 150 * 1024;
        let jpeg = |bytes: &[u8]| bytes.starts_with(&[0xFF, 0xD8, 0xFF]) && bytes.len() <= BUDGET;
        for game in GAMES {
            let marked = ART.iter().find(|(id, _)| *id == game.id).map(|(_, art)| *art);
            let built_in = builtin_art(&GameId::new(game.id));
            match marked {
                None => {
                    assert!(game.sources().is_empty(), "{}: an integration unmarked", game.id);
                    assert!(built_in.is_none(), "{}: known by name only", game.id);
                }
                Some(Art::SteamOnly) => {
                    assert!(game.steam_app_id.is_some(), "{}: Steam-only needs its app", game.id);
                    assert!(built_in.is_none(), "{}: Steam-only", game.id);
                }
                Some(Art::Shipped(art)) => {
                    assert!(jpeg(art.header) && jpeg(art.hero), "{}: two JPEGs", game.id);
                    assert!(!art.credit.trim().is_empty(), "{}: a credit", game.id);
                }
            }
        }
        let shipped = |id: &str| builtin_art(&GameId::new(id)).is_some();
        for id in ["league-of-legends", "battlefield-6", "overwatch", "apex-legends"] {
            assert!(shipped(id), "{id}: not only on Steam");
        }
        assert!(!shipped("cs2") && !shipped("dota-2"), "Steam-only");
    }

    /// Every HUD game and only a HUD game declares what its screen rules need of its settings;
    /// a Steam manifest needs the game's Steam app, a file below `AppData\Local` one name per
    /// folder.
    #[test]
    fn every_hud_game_and_only_a_hud_game_declares_its_needs() {
        for game in GAMES {
            let entries = HUD_NEEDS.iter().filter(|(id, _)| *id == game.id).count();
            assert_eq!(
                entries,
                usize::from(game.hud.is_some()),
                "{}: one entry per HUD game",
                game.id
            );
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

    /// The sources each game brings, as the settings and the engine see them.
    #[test]
    fn the_integrations_bring_their_sources() {
        let sources = |id: &str| by_id(&GameId::new(id)).map(Game::sources).unwrap();
        assert_eq!(sources("cs2"), [GameSource::LocalApiPush]);
        assert_eq!(sources("dota-2"), [GameSource::LocalApiPush]);
        assert_eq!(sources("league-of-legends"), [GameSource::LocalApiPoll]);
        assert_eq!(sources("the-finals"), [GameSource::ScreenRules]);
        assert_eq!(sources("overwatch"), [GameSource::ScreenRules]);
        assert_eq!(sources("apex-legends"), [GameSource::ScreenRules]);
        assert_eq!(sources("kovaaks"), [GameSource::StatsFiles]);
        assert_eq!(sources("aimlab"), [GameSource::StatsFiles]);
        let valorant = [GameSource::LogFile, GameSource::MatchReport, GameSource::ScreenRules];
        assert_eq!(sources("valorant"), valorant);
        assert_eq!(sources("fortnite"), []);
        let pushing: Vec<&str> = gsi_games().map(|game| game.id).collect();
        assert_eq!(pushing, ["cs2", "dota-2"]);
        assert_eq!(by_gsi_app_id(570).map(|game| game.id), Some("dota-2"));
        assert_eq!(by_gsi_app_id(2_073_850).map(|game| game.id), None, "THE FINALS posts nothing");
    }

    /// A push game needs a Steam app (its payloads are routed by it), a component list and a
    /// config folder; a poll game a port and a root; a stats game a root, a folder below it, a
    /// word for its series and, with a history, a database and one statement that only reads; a
    /// log game a folder and a file name; a HUD game at least one language, its codes unique; a
    /// game with a match report a provider, a match length to hold, a host or a loopback root,
    /// and a log, since its log hands over the finished match (`bsp_integration::LogQuery`).
    #[test]
    fn every_integration_is_complete() {
        for game in GAMES {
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
        let declared: Vec<(&str, &[&str])> = GAMES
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
        // What the check refuses: an address is no name, and neither is a URL or a wildcard.
        let refused = [
            "PD.eu.a.pvp.net",
            "pd.eu.a.pvp.net.",
            "localhost",
            "127.0.0.1",
            "https://pd.net",
            "*.pvp.net",
            "",
        ];
        for refused in refused {
            assert!(!dns_name(refused), "{refused}");
        }
        assert!(dns_name("pd.eu.a.pvp.net"));
    }

    /// Every HUD language loads through the detector's loader with its manifest's hashes, made
    /// for its game and its language (`Profile::for_game` checks both). That the kinds a profile
    /// names are its game's declared ones is `events_tests.rs`'.
    #[test]
    fn every_hud_language_loads_for_its_game_and_language() {
        for game in GAMES {
            for language in game.hud.iter().flat_map(|hud| hud.languages) {
                let what = format!("{} hud/{}", game.id, language.code);
                let profile = Profile::for_game(game, Some(language.code)).expect(&what);
                assert_eq!(profile.made_for().language, language.code, "{what}");
            }
        }
    }

    /// The names in the folder `dir`, sorted.
    fn names_in(dir: &std::path::Path) -> Vec<String> {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|error| panic!("{dir:?}: {error}"));
        let mut names: Vec<String> =
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// Every file of every HUD game's `hud/<code>/` folder ships, and nothing else: a mask added
    /// to a folder but not to the game's `GAME` would leave the manifest's hash check unable to
    /// find it. A HUD game's crate is `crates/game-<id>` (crate doc, Adding a game), and every
    /// game crate with a `hud/` folder is a HUD game's. The folders are found at run time, beside
    /// this crate's (rule `testing`, Placement).
    #[test]
    fn every_hud_folder_ships_whole() {
        let here = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo runs the tests");
        let crates = std::path::PathBuf::from(here).join("..");
        let mut with_hud = BTreeSet::new();
        for game in GAMES {
            let Some(hud) = game.hud.as_ref() else { continue };
            let folder = format!("game-{}", game.id);
            let dir = crates.join(&folder).join("hud");
            let mut codes: Vec<&str> = hud.languages.iter().map(|language| language.code).collect();
            codes.sort_unstable();
            assert_eq!(names_in(&dir), codes, "{folder}: one language per folder");
            for language in hud.languages {
                let mut shipped: Vec<&str> = language.files.iter().map(|(name, _)| *name).collect();
                shipped.sort_unstable();
                let files = names_in(&dir.join(language.code));
                assert_eq!(files, shipped, "{folder}/hud/{}", language.code);
            }
            with_hud.insert(folder);
        }
        let folders: BTreeSet<String> = names_in(&crates)
            .into_iter()
            .filter(|name| name.starts_with("game-") && crates.join(name).join("hud").is_dir())
            .collect();
        assert_eq!(folders, with_hud, "every game crate with a hud folder is a HUD game's");
    }
}
