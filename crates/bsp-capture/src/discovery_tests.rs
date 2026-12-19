use bsp_model::game::{DetectedGame, Discovery, GameId, GameStore};
use bsp_model::time::WallTime;

use super::{Claim, FullScreenHold, classify, stem_base, store_folder};

fn remembered(id: &str, exe: &str, found: Discovery, record: bool) -> DetectedGame {
    DetectedGame {
        id: GameId::new(id),
        name: id.to_owned(),
        found,
        executables: vec![exe.to_owned()],
        first_seen: WallTime::from_unix_millis(1),
        last_seen: WallTime::from_unix_millis(1),
        record,
        judged: true,
        misses: 0,
    }
}

#[test]
fn store_folders_name_the_game_on_any_drive_without_case() {
    let cases = [
        (
            r"D:\SteamLibrary\steamapps\common\TargetRange\TargetRange\Binaries\Win64\TargetRange-Win64-Shipping.exe",
            Some((GameStore::Steam, "TargetRange")),
        ),
        (
            r"C:\Program Files (x86)\Steam\SteamApps\Common\Hades II\Ship\Hades2.exe",
            Some((GameStore::Steam, "Hades II")),
        ),
        (r"C:\Program Files\Epic Games\Fortnite\x.exe", Some((GameStore::Epic, "Fortnite"))),
        (
            r"C:\GOG Galaxy\Games\Witcher 3\bin\x64\witcher3.exe",
            Some((GameStore::Gog, "Witcher 3")),
        ),
        (r"E:\GOG Games\Disco Elysium\disco.exe", Some((GameStore::Gog, "Disco Elysium"))),
        (
            r"C:\XboxGames\Forza Horizon 5\Content\ForzaHorizon5.exe",
            Some((GameStore::Xbox, "Forza Horizon 5")),
        ),
        (r"C:\Riot Games\VALORANT\live\VALORANT.exe", Some((GameStore::Riot, "VALORANT"))),
        (
            r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games\Anno 1800\Bin\Win64\Anno1800.exe",
            Some((GameStore::Ubisoft, "Anno 1800")),
        ),
        (
            r"C:\Program Files\EA Games\Battlefield 2042\BF2042.exe",
            Some((GameStore::Ea, "Battlefield 2042")),
        ),
        // The folder must hold the executable; a file straight in the store folder names nothing.
        (r"C:\Steam\steamapps\common\tool.exe", None),
        (r"C:\Games\Hades\Hades.exe", None),
        (r"C:\Ubisoft Game Launcher\upc.exe", None),
    ];
    for (path, expected) in cases {
        assert_eq!(store_folder(path), expected, "{path}");
    }
}

/// The tiers (module doc): the catalog, a game the user added, a store folder, a remembered game
/// by its executable, else unknown. No list of programs: a crash reporter or a browser is judged
/// by the evidence like any other program.
#[test]
fn the_tiers_go_catalog_then_added_then_store_folder_then_remembered_then_unknown() {
    let found = remembered("Celeste", "Celeste.exe", Discovery::Evidence, true);
    let skipped = remembered("Blender-Tool", "tool.exe", Discovery::Evidence, false);
    let store = remembered("Hades", "Hades.exe", Discovery::Store(GameStore::Steam), true);
    let catalog = bsp_games::catalog().with_detected(&[found, skipped, store]);
    let steam = |dir: &str, exe: &str| format!(r"D:\SteamLibrary\steamapps\common\{dir}\{exe}");

    // A listed game wins over its store folder.
    let cs2 = steam(r"Counter-Strike Global Offensive\game\bin\win64", "cs2.exe");
    assert!(
        matches!(classify(&catalog, "cs2.exe", Some(&cs2)), Claim::Listed(g) if g.id.as_str() == "cs2")
    );
    // The remembered game of a folder claims the executables its entry holds.
    let hades = steam("hades", "Hades.exe");
    assert!(
        matches!(classify(&catalog, "Hades.exe", Some(&hades)), Claim::Remembered(g) if g.id.as_str() == "Hades")
    );
    // Another executable in its folder (a crash reporter, a launcher, a second binary) is a
    // candidate of its own, never the remembered game.
    for exe in ["UnityCrashHandler64.exe", "Hades_dx12.exe"] {
        let path = steam("Hades", exe);
        let claim = classify(&catalog, exe, Some(&path));
        assert_eq!(claim, Claim::Store { store: GameStore::Steam, folder: "Hades" }, "{exe}");
    }
    // A store folder without games is judged as any store folder.
    let shared = steam(r"Steamworks Shared\_CommonRedist", "tool.exe");
    let claim = classify(&catalog, "tool.exe", Some(&shared));
    assert_eq!(claim, Claim::Store { store: GameStore::Steam, folder: "Steamworks Shared" });
    // Another folder with the same executable name is another game.
    let other = steam("Hades Fan Remake", "Hades.exe");
    assert_eq!(
        classify(&catalog, "Hades.exe", Some(&other)),
        Claim::Store { store: GameStore::Steam, folder: "Hades Fan Remake" }
    );
    // Outside a store folder: a remembered game by executable, recorded or not, else unknown.
    assert!(
        matches!(classify(&catalog, "celeste.exe", Some(r"C:\Games\Celeste.exe")), Claim::Remembered(g) if g.id.as_str() == "Celeste")
    );
    assert!(
        matches!(classify(&catalog, "tool.exe", Some(r"C:\Tools\tool.exe")), Claim::Off(g) if g.id.as_str() == "Blender-Tool")
    );
    assert_eq!(classify(&catalog, "Game.exe", Some(r"C:\Games\Game.exe")), Claim::Unknown);
    assert_eq!(classify(&catalog, "Game.exe", None), Claim::Unknown, "a denied query has no path");
    assert_eq!(classify(&catalog, "firefox.exe", None), Claim::Unknown, "no list of programs");
}

/// An added game is its executable wherever it lies: in a store folder it is no new store game,
/// and in the folder of a remembered store game it stays the user's game. What the user adds
/// is a game, whatever its name.
#[test]
fn a_game_the_owner_added_is_its_executable_in_any_folder() {
    let added = |id: &str, exe: &str, record| remembered(id, exe, Discovery::Added, record);
    let store = remembered("Hades", "Hades.exe", Discovery::Store(GameStore::Steam), true);
    // A program no catalog game lists: a listed one would be claimed by the catalog first.
    let games = [added("Aim-Drill", "AimDrill.exe", true), added("Old", "old.exe", false), store];
    let catalog = bsp_games::catalog().with_detected(&games);
    let in_steam = r"D:\SteamLibrary\steamapps\common\Aim Drill\AimDrill.exe";
    for path in [Some(in_steam), Some(r"C:\Tools\AimDrill\AimDrill.exe"), None] {
        let claim = classify(&catalog, "aimdrill.exe", path);
        assert!(matches!(claim, Claim::Remembered(g) if g.id.as_str() == "Aim-Drill"), "{path:?}");
    }
    let in_hades = r"D:\SteamLibrary\steamapps\common\Hades\old.exe";
    assert!(
        matches!(classify(&catalog, "old.exe", Some(in_hades)), Claim::Off(g) if g.id.as_str() == "Old")
    );
    let firefox = [added("Firefox", "firefox.exe", true)];
    let catalog = bsp_games::catalog().with_detected(&firefox);
    let claim = classify(&catalog, "firefox.exe", None);
    assert!(matches!(claim, Claim::Remembered(g) if g.id.as_str() == "Firefox"));
}

#[test]
fn a_store_game_the_owner_does_not_record_is_switched_off_in_its_folder() {
    let off =
        remembered("TargetRange", "TargetRange.exe", Discovery::Store(GameStore::Steam), false);
    let catalog = bsp_games::catalog().with_detected(std::slice::from_ref(&off));
    let path = r"D:\SteamLibrary\steamapps\common\TargetRange\TargetRange-Win64-Shipping.exe";
    let claim = classify(&catalog, "TargetRange-Win64-Shipping.exe", Some(path));
    assert_eq!(claim, Claim::Off(&off), "its whole folder, any executable");
}

#[test]
fn stems_lose_their_engine_suffix() {
    assert_eq!(stem_base("TargetRange-Win64-Shipping.exe"), "TargetRange");
    assert_eq!(stem_base("Wukong-WinGDK-Shipping.EXE"), "Wukong");
    assert_eq!(stem_base("r5apex_dx12.exe"), "r5apex");
    assert_eq!(stem_base("RainbowSix_Vulkan.exe"), "RainbowSix");
    assert_eq!(stem_base("Game_x64_dx12.exe"), "Game");
    assert_eq!(stem_base("_dx12.exe"), "_dx12", "a stem is never emptied");
    assert_eq!(stem_base("Hades"), "Hades");
}

#[test]
fn full_screen_holds_only_the_same_window_in_two_scans_in_a_row() {
    let mut hold = FullScreenHold::default();
    assert_eq!(hold.observe(Some(7)), None, "one scan is not enough");
    assert_eq!(hold.observe(Some(7)), Some(7));
    assert_eq!(hold.observe(Some(7)), Some(7), "it keeps holding");
    assert_eq!(hold.observe(Some(8)), None, "another window starts over");
    assert_eq!(hold.observe(None), None);
    assert_eq!(hold.observe(Some(8)), None, "an interrupted hold starts over");
    assert_eq!(hold.observe(Some(8)), Some(8));
}
