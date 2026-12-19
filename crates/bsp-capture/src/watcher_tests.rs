use std::collections::HashMap;

use bsp_model::game::{
    DetectedGame, Detection, Discovery, GameCatalog, GameId, GameProfile, GameStore,
};
use bsp_model::stats::HealthIssue;
use bsp_model::time::{Timestamp, WallTime};

use super::{
    GameSighting, GameWatcher, ProcessImage, Scan, WatchEvent, WindowInfo, in_scope,
    switched_off_in,
};
use crate::evidence::Proven;
use crate::running::{Running, RunningSet, running_games, track_all};

const CS2: u32 = 10;
const FINALS: u32 = 20;
const BROWSER: u32 = 30;
const AIM: u32 = 40;
const INDIE: u32 = 50;
/// A second process of CS2 with a window of its own.
const CS2_SECOND: u32 = 11;

const AIM_EXE: &str = "TargetRange-Win64-Shipping.exe";
const AIM_PATH: &str = r"D:\SteamLibrary\steamapps\common\TargetRange\TargetRange\Binaries\Win64\TargetRange-Win64-Shipping.exe";

fn window(hwnd: isize, pid: u32, area: u64) -> WindowInfo {
    WindowInfo {
        hwnd,
        pid,
        monitor: 1,
        area,
        foreground: false,
        minimized: false,
        full_screen: false,
    }
}

fn front(hwnd: isize, pid: u32, area: u64) -> WindowInfo {
    WindowInfo { foreground: true, ..window(hwnd, pid, area) }
}

fn images() -> HashMap<u32, ProcessImage> {
    HashMap::from([
        (
            CS2,
            ProcessImage::Queried(
                r"C:\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"
                    .to_owned(),
            ),
        ),
        (FINALS, ProcessImage::Queried("Discovery-d.exe".to_owned())),
        (
            BROWSER,
            ProcessImage::Queried(r"C:\Program Files\Mozilla Firefox\firefox.exe".to_owned()),
        ),
        (AIM, ProcessImage::Queried(AIM_PATH.to_owned())),
        (INDIE, ProcessImage::Queried(r"C:\Games\Celeste\Celeste.exe".to_owned())),
        (CS2_SECOND, ProcessImage::Denied(Some("cs2.exe".to_owned()))),
    ])
}

fn sighting(game: &str, pid: u32, hwnd: isize) -> GameSighting {
    GameSighting { game: GameId::new(game), pid, hwnd, monitor: 1, elevated: false, detected: None }
}

fn detected(
    game: &str,
    pid: u32,
    hwnd: isize,
    name: &str,
    found: Discovery,
    exe: &str,
) -> GameSighting {
    let detection = Detection { name: name.to_owned(), found, executable: exe.to_owned() };
    GameSighting { detected: Some(detection), ..sighting(game, pid, hwnd) }
}

fn aim(hwnd: isize) -> GameSighting {
    let steam = Discovery::Store(GameStore::Steam);
    detected("TargetRange", AIM, hwnd, "TargetRange", steam, AIM_EXE)
}

fn remembered(id: &str, name: &str, found: Discovery, exe: &str, record: bool) -> DetectedGame {
    DetectedGame {
        id: GameId::new(id),
        name: name.to_owned(),
        found,
        executables: vec![exe.to_owned()],
        first_seen: WallTime::from_unix_millis(1),
        last_seen: WallTime::from_unix_millis(1),
        record,
        judged: true,
        misses: 0,
    }
}

/// The processes `pids` as the evidence proved them, their window titled `title`.
fn proven(pids: &[u32], title: &str) -> Vec<Proven> {
    pids.iter().map(|&pid| Proven { pid, title: title.to_owned() }).collect()
}

#[test]
fn within_a_game_an_unminimised_window_beats_a_minimised_and_the_one_seen_before_a_larger() {
    let catalog = bsp_games::catalog();
    let mut minimised = window(101, CS2, 9_000_000);
    minimised.minimized = true;
    let splash = window(102, CS2, 200_000);
    let main = window(103, CS2, 3_686_400);
    let all = [minimised, splash, main];
    assert_eq!(running(&catalog, &all, &[]), [sighting("cs2", CS2, 103)]);
    // The window captured so far stays while it is shown, even when a larger one appears.
    let before = [sighting("cs2", CS2, 102)];
    assert_eq!(running(&catalog, &all, &before), before);
    // A game whose only window is minimised is still running.
    assert_eq!(running(&catalog, &[minimised], &[]), [sighting("cs2", CS2, 101)]);
}

#[test]
fn a_denied_query_matches_by_listed_name_and_marks_the_game_elevated() {
    let windows = [window(100, CS2, 1000)];
    let catalog = bsp_games::catalog();
    let run_with = |image: ProcessImage| {
        let images = HashMap::from([(CS2, image)]);
        let scan = Scan { windows: &windows, images: &images, title: "", held: None, proven: &[] };
        running_games(&catalog, &scan, &[]).games
    };
    let seen = run_with(ProcessImage::Denied(Some("cs2.exe".to_owned())));
    assert!(seen[0].elevated);
    assert_eq!(seen[0].health_issue(), Some(HealthIssue::GameElevated));
    // Without a name nothing can match; an unknown or ended process neither.
    for image in [ProcessImage::Denied(None), ProcessImage::Unknown] {
        assert_eq!(run_with(image), []);
    }
    assert_eq!(running(&catalog, &[window(300, BROWSER, 1000)], &[]), []);
}

/// A new store game counts once the evidence proved its process, then stays behind a browser; an
/// executable a remembered store game's entry does not hold joins that entry once proven.
#[test]
fn a_new_store_game_counts_once_proven_and_then_stays_behind_a_browser() {
    let catalog = bsp_games::catalog();
    let in_front = [front(400, AIM, 3_686_400)];
    assert_eq!(running(&catalog, &in_front, &[]), [], "in front, not proven: no game yet");
    let started = running_in(&catalog, &in_front, &proven(&[AIM], ""), &[]).games;
    assert_eq!(started, [aim(400)], "named by its folder");
    // The user focuses the browser: the game stays, as the catalog's games do.
    let windows = [window(400, AIM, 3_686_400), front(300, BROWSER, 9_000_000)];
    assert_eq!(running(&catalog, &windows, &started), started);
    // A remembered store game whose entry holds another executable: this one is a candidate of
    // its own, and once proven it joins the entry under its id and name.
    let steam = Discovery::Store(GameStore::Steam);
    let known = [remembered("TargetRange-2", "targetrange", steam, "other.exe", true)];
    let catalog = catalog.with_detected(&known);
    assert_eq!(running(&catalog, &windows, &[]), [], "a launcher beside it does not ride on it");
    let seen = running_in(&catalog, &windows, &proven(&[AIM], ""), &[]).games;
    assert_eq!(seen[0].game.as_str(), "TargetRange-2");
    let detection = seen[0].detected.clone().map(|d| (d.name, d.executable));
    assert_eq!(detection, Some(("targetrange".to_owned(), AIM_EXE.to_owned())));
}

/// A program nothing names counts once the evidence proved it, named by the title it had then; a
/// new title keeps the game; no list of programs decides anything.
#[test]
fn a_proven_program_is_named_by_its_title_and_a_new_title_keeps_the_game() {
    let catalog = bsp_games::catalog();
    let windows = [front(500, INDIE, 2_073_600)];
    assert_eq!(running(&catalog, &windows, &[]), [], "not proven yet");
    let mut seen = running_in(&catalog, &windows, &proven(&[INDIE], "  Celeste  "), &[]).games;
    let expected = detected("Celeste", INDIE, 500, "Celeste", Discovery::Evidence, "Celeste.exe");
    assert_eq!(seen, std::slice::from_ref(&expected));
    // The title changes: the same game, the same name.
    let later = running_in(&catalog, &windows, &proven(&[INDIE], "Chapter 2"), &seen).games;
    assert_eq!(track_all(&mut seen, later), [], "no change to report");
    // An empty title names it by the stem.
    let seen = running_in(&catalog, &windows, &proven(&[INDIE], ""), &[]).games;
    assert_eq!(seen[0].detected.as_ref().map(|d| d.name.as_str()), Some("Celeste"));
    // A browser is no game because the evidence does not prove it, never by its name.
    let browser = [front(300, BROWSER, 9_000_000)];
    assert_eq!(running(&catalog, &browser, &[]), []);
}

/// A game the user added by its program file records windowed, behind another program, outside
/// every store folder.
#[test]
fn a_windowed_game_the_owner_added_is_sighted_outside_every_store_folder() {
    // `C:\Games\Celeste\Celeste.exe`: no store folder, and its window never covers its monitor.
    let windowed = [window(500, INDIE, 1_000_000), front(300, BROWSER, 9_000_000)];
    assert_eq!(running(&bsp_games::catalog(), &windowed, &[]), [], "not added, nothing names it");
    let added = [remembered("Celeste", "Celeste", Discovery::Added, "celeste.exe", true)];
    let catalog = bsp_games::catalog().with_detected(&added);
    let celeste = detected("Celeste", INDIE, 500, "Celeste", Discovery::Added, "Celeste.exe");
    assert_eq!(running(&catalog, &windowed, &[]), [celeste], "behind the browser");
}

#[test]
fn a_remembered_game_the_owner_does_not_record_is_skipped_and_its_run_ends() {
    let steam = Discovery::Store(GameStore::Steam);
    let off = [remembered("TargetRange", "TargetRange", steam, AIM_EXE, false)];
    let catalog = bsp_games::catalog().with_detected(&off);
    let windows = [front(400, AIM, 3_686_400)];
    assert_eq!(running(&catalog, &windows, &[]), [], "not picked up");
    let mut current = vec![aim(400)];
    let seen = running(&catalog, &windows, &current);
    assert_eq!(seen, [], "a game seen before does not keep it");
    assert_eq!(
        track_all(&mut current, seen),
        [WatchEvent::GameGone { game: GameId::new("TargetRange"), pid: AIM }]
    );
    // A remembered game found by evidence is skipped by its executable, proven or not.
    let off = [remembered("Celeste", "Celeste", Discovery::Evidence, "celeste.exe", false)];
    let catalog = bsp_games::catalog().with_detected(&off);
    let windows = [front(500, INDIE, 2_073_600)];
    assert_eq!(running_in(&catalog, &windows, &proven(&[INDIE], "Celeste"), &[]).games, []);
}

/// The tray's way back: a switched-off game that has a window is named, never sighted.
#[test]
fn a_switched_off_game_with_a_window_is_named_the_foreground_one_first() {
    let steam = Discovery::Store(GameStore::Steam);
    let off = [
        remembered("TargetRange", "TargetRange", steam, AIM_EXE, false),
        remembered("Celeste", "Celeste", Discovery::Evidence, "celeste.exe", false),
    ];
    let catalog = bsp_games::catalog().with_detected(&off);
    let images = images();
    let named = |windows: &[WindowInfo]| {
        let scan = Scan { windows, images: &images, title: "", held: None, proven: &[] };
        switched_off_in(&catalog, &scan)
    };
    let aim = GameId::new("TargetRange");
    assert_eq!(named(&[window(400, AIM, 100), front(100, CS2, 100)]), Some(aim), "beside CS2");
    let both = [window(400, AIM, 100), front(500, INDIE, 100)];
    assert_eq!(named(&both), Some(GameId::new("Celeste")), "the foreground one");
    assert_eq!(running(&catalog, &both, &[]), [], "and neither runs");
    assert_eq!(named(&[front(100, CS2, 100), window(300, BROWSER, 100)]), None);
}

/// The engine's end-to-end check's process (module doc, Process scope).
const TEST: u32 = 60;
const TEST_EXE: &str = "bsp_engine-0123456789abcdef.exe";

/// The running games of one scan as a watcher limited to `only` makes it
/// (`GameWatcher::scan_all`): the windows of other processes go first; every process left is
/// proven, its window titled `title`.
fn running_scoped(
    catalog: &GameCatalog,
    windows: &[WindowInfo],
    only: Option<&[u32]>,
    title: &str,
    before: &[GameSighting],
) -> Vec<GameSighting> {
    let mut images = images();
    let path = format!(r"C:\src\backspin\target\debug\deps\{TEST_EXE}");
    images.insert(TEST, ProcessImage::Queried(path));
    let mut kept = Vec::new();
    let windows = in_scope(windows, only, &mut kept);
    let pids: Vec<u32> = windows.iter().map(|w| w.pid).collect();
    let proven = proven(&pids, title);
    let scan = Scan { windows, images: &images, title, held: None, proven: &proven };
    running_games(catalog, &scan, before).games
}

/// The engine's end-to-end check (module doc, Process scope): a watcher limited to the test's
/// window process never sights a game beside it, a built-in one or a detected one (by its store
/// folder or its evidence), so no run begins for that game.
#[test]
fn a_built_in_or_detected_game_beside_the_scoped_process_is_never_sighted() {
    let test_game = GameProfile {
        id: GameId::new("bsp-e2e-pattern"),
        name: "Pattern window".to_owned(),
        executables: vec![TEST_EXE.to_owned()],
        sources: Vec::new(),
    };
    let mut listed = bsp_games::catalog().games().to_vec();
    listed.push(test_game);
    let catalog = GameCatalog::new(listed);
    let test = sighting("bsp-e2e-pattern", TEST, 600);
    let only = Some(&[TEST][..]);
    let full_screen = |w: WindowInfo| WindowInfo { full_screen: true, ..w };
    let finals = full_screen(front(200, FINALS, 3_686_400));
    let celeste = full_screen(front(500, INDIE, 2_073_600));
    let celeste_seen =
        detected("Celeste", INDIE, 500, "Celeste", Discovery::Evidence, "Celeste.exe");
    let beside = [
        (finals, "THE FINALS", sighting("the-finals", FINALS, 200)),
        (front(400, AIM, 3_686_400), "TargetRange", aim(400)),
        (celeste, "Celeste", celeste_seen),
    ];
    for (other, title, seen_alone) in beside {
        let name = seen_alone.game.as_str().to_owned();
        // The whole desktop sights it: the case is real.
        assert_eq!(running_scoped(&catalog, &[other], None, title, &[]), [seen_alone]);
        // Limited to the test's process: its window alone, also with the game in front.
        let both = [window(600, TEST, 921_600), other];
        let mut current = Vec::new();
        let seen = running_scoped(&catalog, &both, only, title, &current);
        assert_eq!(seen, std::slice::from_ref(&test), "beside {name}");
        track_all(&mut current, seen);
        let seen = running_scoped(&catalog, &both, only, title, &current);
        assert_eq!(track_all(&mut current, seen), [], "no change beside {name}");
        // The test's window closes: its game is gone, and the other is still not sighted.
        let seen = running_scoped(&catalog, &[other], only, title, &current);
        let gone = WatchEvent::GameGone { game: test.game.clone(), pid: TEST };
        assert_eq!(track_all(&mut current, seen), [gone], "beside {name}");
    }
}

/// The running games of one scan of `windows` (`crate::running`) with the processes the evidence
/// proved.
fn running_in(
    catalog: &GameCatalog,
    windows: &[WindowInfo],
    proven: &[Proven],
    before: &[GameSighting],
) -> Running {
    let images = images();
    let scan = Scan { windows, images: &images, title: "", held: None, proven };
    running_games(catalog, &scan, before)
}

/// The running games' sightings of a scan in which the evidence proved nothing.
fn running(
    catalog: &GameCatalog,
    windows: &[WindowInfo],
    before: &[GameSighting],
) -> Vec<GameSighting> {
    running_in(catalog, windows, &[], before).games
}

#[test]
fn two_catalog_games_both_run_whichever_is_in_front() {
    let catalog = bsp_games::catalog();
    let both = vec![sighting("cs2", CS2, 100), sighting("the-finals", FINALS, 200)];
    let fronts = [
        [front(100, CS2, 4_000_000), window(200, FINALS, 100), window(300, BROWSER, 9_000_000)],
        [window(100, CS2, 4_000_000), front(200, FINALS, 100), window(300, BROWSER, 9_000_000)],
        [window(100, CS2, 4_000_000), window(200, FINALS, 100), front(300, BROWSER, 9_000_000)],
    ];
    for windows in fronts {
        assert_eq!(running(&catalog, &windows, &[]), both);
        assert_eq!(running(&catalog, &windows, &both), both, "seen again, unchanged");
    }
}

#[test]
fn a_store_game_runs_beside_a_catalog_game_once_proven_and_stays_once_seen() {
    let cs2 = sighting("cs2", CS2, 100);
    // A remembered store game counts once its start check passed, in front or behind.
    let steam = Discovery::Store(GameStore::Steam);
    let known = [remembered("TargetRange-2", "targetrange", steam, AIM_EXE, true)];
    let catalog = bsp_games::catalog().with_detected(&known);
    for windows in [
        [window(100, CS2, 3_686_400), front(400, AIM, 3_686_400)],
        [front(100, CS2, 3_686_400), window(400, AIM, 3_686_400)],
    ] {
        assert_eq!(running(&catalog, &windows, &[]), std::slice::from_ref(&cs2), "not yet");
        let seen = running_in(&catalog, &windows, &proven(&[AIM], ""), &[]).games;
        let ids: Vec<&str> = seen.iter().map(|s| s.game.as_str()).collect();
        assert_eq!(ids, ["cs2", "TargetRange-2"]);
        assert_eq!(seen.get(1).and_then(GameSighting::found), Some(steam));
    }
    // A new store game counts once proven, beside the catalog game.
    let catalog = bsp_games::catalog();
    let in_front = [window(100, CS2, 3_686_400), front(400, AIM, 3_686_400)];
    let before = std::slice::from_ref(&cs2);
    assert_eq!(running(&catalog, &in_front, before), before);
    let seen = running_in(&catalog, &in_front, &proven(&[AIM], ""), before).games;
    assert_eq!(seen, [cs2.clone(), aim(400)], "named by its folder");
    // Once seen it is kept when it falls behind, until the engine remembers it.
    let behind = [front(100, CS2, 3_686_400), window(400, AIM, 3_686_400)];
    assert_eq!(running(&catalog, &behind, &seen), seen);
}

/// GD-2: a remembered game found by evidence records only once its start check passed, and keeps
/// running once the watcher runs it; T3 Code, remembered by full screen, never drew in its
/// process.
#[test]
fn a_remembered_game_runs_beside_a_catalog_game_only_once_its_start_check_passed() {
    let on = [remembered("Celeste", "Celeste", Discovery::Evidence, "celeste.exe", true)];
    let catalog = bsp_games::catalog().with_detected(&on);
    let windows = [front(100, CS2, 3_686_400), window(500, INDIE, 2_073_600)];
    let cs2 = sighting("cs2", CS2, 100);
    let not_drawn = running(&catalog, &windows, &[]);
    assert_eq!(not_drawn, std::slice::from_ref(&cs2), "no start check passed: not recorded");
    let seen = running_in(&catalog, &windows, &proven(&[INDIE], ""), &[]).games;
    let celeste = detected("Celeste", INDIE, 500, "Celeste", Discovery::Evidence, "Celeste.exe");
    assert_eq!(seen, [cs2.clone(), celeste.clone()]);
    assert_eq!(
        seen.iter().map(GameSighting::found).collect::<Vec<_>>(),
        [None, Some(Discovery::Evidence)]
    );
    // Once it runs, it stays without the check (a game remembered while it ran).
    assert_eq!(running(&catalog, &windows, &seen), [cs2, celeste]);
}

/// The evidence decides beside a running game too (it judges an unknown program only while no
/// other game runs): an unproven program's process maps to no game, a proven one runs beside it.
#[test]
fn a_program_runs_beside_a_catalog_game_only_once_proven() {
    let catalog = bsp_games::catalog();
    let celeste = detected("Celeste", INDIE, 500, "Celeste", Discovery::Evidence, "Celeste.exe");
    let beside = [window(100, CS2, 3_686_400), front(500, INDIE, 2_073_600)];
    let seen = running_in(&catalog, &beside, &[], &[]);
    assert_eq!(seen.games, [sighting("cs2", CS2, 100)]);
    assert!(seen.processes.iter().all(|(pid, _)| *pid != INDIE), "its process maps to none");
    let seen = running_in(&catalog, &beside, &proven(&[INDIE], "Celeste"), &[]).games;
    assert_eq!(seen, [sighting("cs2", CS2, 100), celeste]);
}

#[test]
fn one_game_exiting_is_gone_and_leaves_the_other() {
    let catalog = bsp_games::catalog();
    let mut current = Vec::new();
    let both = [window(100, CS2, 3_686_400), front(200, FINALS, 3_686_400)];
    let cs2 = sighting("cs2", CS2, 100);
    let finals = sighting("the-finals", FINALS, 200);
    let seen = running(&catalog, &both, &current);
    assert_eq!(
        track_all(&mut current, seen),
        [WatchEvent::GameSeen(cs2.clone()), WatchEvent::GameSeen(finals.clone())]
    );
    let seen = running(&catalog, &both, &current);
    assert_eq!(track_all(&mut current, seen), [], "nothing changed");
    // CS2 exits while THE FINALS stays behind a browser.
    let finals_left = [window(200, FINALS, 3_686_400), front(300, BROWSER, 9_000_000)];
    let seen = running(&catalog, &finals_left, &current);
    let gone = WatchEvent::GameGone { game: cs2.game, pid: CS2 };
    assert_eq!(track_all(&mut current, seen), [gone]);
    assert_eq!(current, std::slice::from_ref(&finals), "the other game is untouched");
    // A retarget of the one left is seen again; its exit is gone.
    let moved = GameSighting { monitor: 2, ..finals.clone() };
    let events = track_all(&mut current, vec![moved.clone()]);
    assert_eq!(events, [WatchEvent::GameSeen(moved)]);
    let gone = WatchEvent::GameGone { game: finals.game, pid: FINALS };
    assert_eq!(track_all(&mut current, Vec::new()), [gone]);
    assert_eq!(track_all(&mut current, Vec::new()), []);
}

#[test]
fn focus_maps_a_second_process_of_a_game_to_it_and_an_unknown_process_to_none() {
    let catalog = bsp_games::catalog();
    let windows = [
        front(100, CS2, 3_686_400),
        window(101, CS2_SECOND, 200_000),
        window(200, FINALS, 3_686_400),
        window(300, BROWSER, 9_000_000),
    ];
    // The focus source is scripted: the foreground process at each poll, by the poll's time.
    let script = [Some(CS2_SECOND), Some(FINALS), Some(CS2), Some(BROWSER), Some(99), None];
    let source = move |now: Timestamp| {
        let poll = usize::try_from(now.as_hns()).expect("a poll index");
        script.get(poll).copied().flatten()
    };
    let mut watcher = GameWatcher::new(catalog.clone()).with_focus(Box::new(source));
    assert_eq!(watcher.focus(Timestamp::from_hns(0)), None, "no scan, no game");
    apply(&mut watcher.running, &catalog, &windows);
    assert_eq!(watcher.running(), [sighting("cs2", CS2, 100), sighting("the-finals", FINALS, 200)]);
    let polls: Vec<Option<GameId>> =
        (0..6).map(|poll| watcher.focus(Timestamp::from_hns(poll))).collect();
    let cs2 = Some(GameId::new("cs2"));
    let finals = Some(GameId::new("the-finals"));
    assert_eq!(polls, [cs2.clone(), finals, cs2, None, None, None]);
}

/// One scan of `windows` in which the evidence proved every process but the browser's, folded
/// into `set` as `GameWatcher::scan_all` folds it.
fn apply(set: &mut RunningSet, catalog: &GameCatalog, windows: &[WindowInfo]) -> Vec<WatchEvent> {
    let pids: Vec<u32> = windows.iter().map(|w| w.pid).filter(|&pid| pid != BROWSER).collect();
    apply_proven(set, catalog, windows, &pids)
}

/// One scan of `windows` in which the evidence proved the processes `pids`, folded into `set`.
fn apply_proven(
    set: &mut RunningSet,
    catalog: &GameCatalog,
    windows: &[WindowInfo],
    pids: &[u32],
) -> Vec<WatchEvent> {
    let images = images();
    let proven = proven(pids, "");
    let scan = Scan { windows, images: &images, title: "", held: None, proven: &proven };
    set.apply(catalog, &scan)
}

#[test]
fn a_new_catalog_keeps_the_set_and_reports_what_left() {
    let steam = Discovery::Store(GameStore::Steam);
    let aim_on = [remembered("TargetRange-2", "TargetRange", steam, AIM_EXE, true)];
    let mut watcher = GameWatcher::new(bsp_games::catalog().with_detected(&aim_on));
    let three =
        [window(100, CS2, 3_686_400), window(200, FINALS, 3_686_400), front(400, AIM, 3_686_400)];
    let cs2 = sighting("cs2", CS2, 100);
    let finals = sighting("the-finals", FINALS, 200);
    let aim_seen = detected("TargetRange-2", AIM, 400, "TargetRange", steam, AIM_EXE);
    assert_eq!(apply(&mut watcher.running, &watcher.catalog, &three).len(), 3);
    // A new catalog (another game remembered) while THE FINALS exits: it is gone, the games
    // that stayed are not seen again, and the focus still knows them before the next scan.
    let indie = remembered("Celeste", "Celeste", Discovery::Evidence, "celeste.exe", true);
    watcher.set_catalog(bsp_games::catalog().with_detected(&[aim_on[0].clone(), indie]));
    assert_eq!(watcher.running.game_of(CS2), Some(cs2.game.clone()));
    let finals_gone = [window(100, CS2, 3_686_400), front(400, AIM, 3_686_400)];
    let gone = WatchEvent::GameGone { game: finals.game, pid: FINALS };
    assert_eq!(apply(&mut watcher.running, &watcher.catalog, &finals_gone), [gone]);
    assert_eq!(watcher.running(), [cs2.clone(), aim_seen.clone()]);
    // The user switches the store game off: it is gone, CS2 is untouched.
    let aim_off = [remembered("TargetRange-2", "TargetRange", steam, AIM_EXE, false)];
    watcher.set_catalog(bsp_games::catalog().with_detected(&aim_off));
    let gone = WatchEvent::GameGone { game: aim_seen.game, pid: AIM };
    assert_eq!(apply(&mut watcher.running, &watcher.catalog, &finals_gone), [gone]);
    assert_eq!(watcher.running(), std::slice::from_ref(&cs2));
}

#[test]
fn a_game_the_new_catalog_no_longer_holds_is_gone_whatever_its_windows() {
    let added = [remembered("TargetRange-2", "TargetRange", Discovery::Added, AIM_EXE, true)];
    let mut watcher = GameWatcher::new(bsp_games::catalog().with_detected(&added));
    let behind = [front(100, CS2, 3_686_400), window(400, AIM, 3_686_400)];
    let aim_seen = detected("TargetRange-2", AIM, 400, "TargetRange", Discovery::Added, AIM_EXE);
    let events = apply(&mut watcher.running, &watcher.catalog, &behind);
    assert_eq!(events.len(), 2);
    assert_eq!(watcher.running.game_of(AIM), Some(aim_seen.game.clone()));
    // The user removes the added game while its window stays behind CS2: no game keeps it.
    watcher.set_catalog(bsp_games::catalog());
    assert_eq!(watcher.running.game_of(AIM), None, "its process maps to no game at once");
    // The evidence judges its process afresh under the new catalog, so nothing proves it yet.
    let gone = WatchEvent::GameGone { game: aim_seen.game, pid: AIM };
    let unproven = |watcher: &mut GameWatcher| {
        apply_proven(&mut watcher.running, &watcher.catalog, &behind, &[CS2])
    };
    assert_eq!(unproven(&mut watcher), [gone]);
    assert_eq!(watcher.running(), [sighting("cs2", CS2, 100)]);
    assert_eq!(unproven(&mut watcher), []);
}
