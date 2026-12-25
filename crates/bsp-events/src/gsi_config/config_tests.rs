//! Must-tests of the config writer and the library lookup (rule `testing`, parsers of external
//! data; persistence) on the shipped push games (`bsp-games`). Files go to a fresh folder under the
//! system temp folder, never into a real game folder; the Steam library layouts are made up.

use std::fs;
use std::path::{Path, PathBuf};

use bsp_model::game::GameId;

use super::*;

fn cs2() -> &'static Game {
    bsp_games::by_id(&GameId::new("cs2")).expect("CS2 is registered")
}

fn dota2() -> &'static Game {
    bsp_games::by_id(&GameId::new("dota-2")).expect("Dota 2 is registered")
}

/// `game`'s push definition and Steam app.
fn push(game: &Game) -> (&GsiDef, u32) {
    let gsi = game.gsi.as_ref().expect("a push game");
    (gsi, game.steam_app_id.expect("a push game has its Steam app"))
}

/// The lookup of `game`'s config folder over a made-up `libraryfolders` text.
fn lookup(
    game: &Game,
    libraryfolders: &str,
    steam: &Path,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let (gsi, app_id) = push(game);
    config_dir_in(gsi, app_id, libraryfolders, steam, is_dir)
}

/// A fresh, empty folder for one test; removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("bsp-events-{}-{name}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _left_for_the_os = fs::remove_dir_all(&self.0);
    }
}

/// The `"Backspin"` block of the file at `path`, which starts without a byte-order mark.
fn read_config(path: &Path) -> Vdf {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(b"\"Backspin\""), "no byte-order mark");
    let root = vdf::parse(&String::from_utf8(bytes).unwrap()).unwrap();
    root.get("Backspin").unwrap().clone()
}

#[test]
fn install_writes_the_config_and_replaces_an_earlier_one() {
    let dir = TempDir::new("install");
    let token = "0123456789abcdef0123456789abcdef";
    let path = install(cs2(), &dir.0, 52_317, token).unwrap();
    assert_eq!(path, dir.0.join(CONFIG_FILE));
    let config = read_config(&path);
    let field = |key: &str| config.get(key).and_then(Vdf::as_text).map(str::to_owned);
    assert_eq!(field("uri").as_deref(), Some("http://127.0.0.1:52317"));
    assert_eq!(field("buffer").as_deref(), Some("0.0"));
    let auth = config.get("auth").and_then(|a| a.get("token")).and_then(Vdf::as_text);
    assert_eq!(auth, Some(token));
    let data = config.get("data").unwrap();
    for component in ["provider", "map", "round", "player_id", "player_state", "player_weapons"] {
        assert_eq!(data.get(component).and_then(Vdf::as_text), Some("1"), "{component}");
    }

    install(cs2(), &dir.0, 50_000, token).unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains("http://127.0.0.1:50000"));
    let names: Vec<_> = fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, [CONFIG_FILE], "no temp file is left");
}

#[test]
fn the_dota_2_config_asks_for_its_components_and_makes_its_missing_folder() {
    let cfg = TempDir::new("dota-cfg");
    let dir = cfg.0.join("gamestate_integration");
    let path = install(dota2(), &dir, 52_317, "abc123").unwrap();
    assert_eq!(path, dir.join(CONFIG_FILE));
    let config = read_config(&path);
    let data = config.get("data").unwrap();
    let asked: Vec<_> = data.entries().iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(asked, ["provider", "map", "player"], "nothing the tracker does not read");
    // The folder exists now: a second install replaces the file in it.
    install(dota2(), &dir, 50_000, "abc123").unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains("http://127.0.0.1:50000"));
    // Remove leaves the folder, which may hold other programs' files.
    uninstall(&dir, "abc123").unwrap();
    assert!(!path.exists());
    assert!(dir.is_dir());
}

#[test]
fn install_refuses_tokens_that_would_break_the_file_and_a_missing_folder() {
    let dir = TempDir::new("refuse");
    for token in ["", "a\"b", "with space", &"x".repeat(65)] {
        let error = install(cs2(), &dir.0, 52_317, token).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{token:?}");
    }
    let missing = dir.0.join("no-such-game");
    let error = install(cs2(), &missing, 52_317, "abc").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!missing.exists(), "the game's folder is not ours to create");
    // Dota 2 creates only the last folder, never the game's `cfg` above it.
    let dota = dir.0.join("no-cfg").join("gamestate_integration");
    let error = install(dota2(), &dota, 52_317, "abc").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!dir.0.join("no-cfg").exists());
    // A game without a push integration has no file to write.
    let league = bsp_games::by_id(&GameId::new("league-of-legends")).unwrap();
    let error = install(league, &dir.0, 52_317, "abc").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(find_config_dir(league, &dir.0), None);
}

#[test]
fn uninstall_removes_only_a_file_with_our_token_and_accepts_its_absence() {
    let dir = TempDir::new("uninstall");
    install(cs2(), &dir.0, 52_317, "abc123").unwrap();
    uninstall(&dir.0, "other456").unwrap();
    assert!(dir.0.join(CONFIG_FILE).exists(), "another data folder's file stays");
    fs::write(dir.0.join(format!("{CONFIG_FILE}.tmp")), b"\"Backsp").unwrap();
    uninstall(&dir.0, "abc123").unwrap();
    assert!(!dir.0.join(CONFIG_FILE).exists());
    assert!(
        !dir.0.join(format!("{CONFIG_FILE}.tmp")).exists(),
        "a failed write's leftover goes too"
    );
    uninstall(&dir.0, "abc123").unwrap();
}

#[test]
fn a_second_program_keeps_its_own_file_beside_ours() {
    let dir = TempDir::new("second");
    let ours = install(cs2(), &dir.0, 1, "abc").unwrap();
    let other = install_as("gamestate_integration_other.cfg", cs2(), &dir.0, 2, "def").unwrap();
    uninstall_as("gamestate_integration_other.cfg", &dir.0, "def").unwrap();
    assert!(ours.exists() && !other.exists());
}

#[test]
fn tokens_are_32_hex_digits_from_the_system_rng() {
    let a = new_token().unwrap();
    let b = new_token().unwrap();
    assert_eq!(a.len(), 32);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{a}");
    assert_ne!(a, b);
}

const LIBRARIES: &str = r#"
"libraryfolders"
{
    "0"
    {
        "path"  "C:\\Program Files (x86)\\Steam"
        "apps"  { "228980" "1000" "570" "40000000000" }
    }
    "1"
    {
        "path"  "D:\\SteamLibrary"
        "apps"  { "730" "38000000000" "2073850" "150000000000" }
    }
}
"#;

fn cfg_of(library: &str) -> PathBuf {
    Path::new(library)
        .join("steamapps")
        .join("common")
        .join("Counter-Strike Global Offensive")
        .join("game")
        .join("csgo")
        .join("cfg")
}

fn dota_cfg_of(library: &str) -> PathBuf {
    Path::new(library)
        .join("steamapps")
        .join("common")
        .join("dota 2 beta")
        .join("game")
        .join("dota")
        .join("cfg")
}

#[test]
fn the_cs2_folder_is_found_in_the_library_that_lists_app_730() {
    let steam = Path::new(r"C:\Program Files (x86)\Steam");
    let found = lookup(cs2(), LIBRARIES, steam, |_| true);
    assert_eq!(found, Some(cfg_of(r"D:\SteamLibrary")));
    // Listed but not there (moved by hand): the other libraries are tried.
    let only_c = cfg_of(r"C:\Program Files (x86)\Steam");
    let found = lookup(cs2(), LIBRARIES, steam, |dir| dir == only_c);
    assert_eq!(found, Some(only_c));
    assert_eq!(lookup(cs2(), LIBRARIES, steam, |_| false), None);
}

#[test]
fn the_dota_2_folder_is_found_by_its_cfg_folder_in_the_library_that_lists_app_570() {
    let steam = Path::new(r"D:\SteamLibrary");
    let cfg = dota_cfg_of(r"C:\Program Files (x86)\Steam");
    let found = lookup(dota2(), LIBRARIES, steam, |_| true);
    assert_eq!(found, Some(cfg.join("gamestate_integration")));
    // A fresh install without `gamestate_integration`: its `cfg` is enough.
    let found = lookup(dota2(), LIBRARIES, steam, |dir| dir == cfg);
    assert_eq!(found, Some(cfg.join("gamestate_integration")));
    // Without the game's `cfg` nothing is found, whatever else exists.
    let csgo = cfg_of(r"D:\SteamLibrary");
    assert_eq!(lookup(dota2(), LIBRARIES, steam, |dir| dir == csgo), None);
}

#[test]
fn the_old_library_format_and_a_missing_list_still_find_the_game() {
    let old = r#""LibraryFolders" { "TimeNextStatsReport" "1500000000" "1" "E:\\Games\\Steam" }"#;
    let steam = Path::new(r"C:\Steam");
    let find = |text: &str, wanted: &Path| lookup(cs2(), text, steam, |dir| dir == wanted);
    let e = cfg_of(r"E:\Games\Steam");
    assert_eq!(find(old, &e), Some(e.clone()));
    assert_eq!(find(old, &cfg_of("1500000000")), None);
    let in_steam = cfg_of(r"C:\Steam");
    assert_eq!(find("", &in_steam), Some(in_steam.clone()));
    assert_eq!(find("\"broken", &in_steam), Some(in_steam.clone()));
}
