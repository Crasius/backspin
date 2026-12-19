//! Walkthroughs of Add a game's Running now card (`ui::games::add`, "1 · Spotlight"): the program
//! that draws the most stands alone in the spotlight with "Draws the most right now", its folder
//! and one Add; the others follow under "Also running", each with its own Add; one program shows no
//! "Also running"; every Add sends its program's file, and while one waits every Add is disabled
//! and its line says so. A program whose game the app knows stays in the list as recognized: Record
//! for a game the user switched off (its file goes to the recorder), Open for one that records (its
//! page). One test saves the screenshots (`BSP_SHOTS`).

use std::path::PathBuf;

use bsp_ipc::{Command, Notice, RunningProgram};
use bsp_model::game::{DetectedGame, Discovery, GameId};
use bsp_model::time::WallTime;
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::Settle as _;
use super::{Scratch, State, harness, press, rect_of, show_page, shows, writes_end};
use crate::Page;
use crate::ui::games::add;

const AREA: Vec2 = vec2(1212.0, 900.0);
const WAITING: &str = "The recorder looks at the file.";
const DRAWS_MOST: &str = "Draws the most right now";
const ALSO_RUNNING: &str = "Also running";

fn program(path: &str, name: &str) -> RunningProgram {
    RunningProgram { path: PathBuf::from(path), name: name.to_owned() }
}

/// Four programs, the one that draws the most first (none on the gallery).
fn four() -> Vec<RunningProgram> {
    vec![
        program(r"D:\Games\Celeste\Celeste.exe", "Celeste"),
        program(r"C:\Program Files\Blender Foundation\Blender 4.3\blender.exe", "Blender 4.3"),
        program(r"C:\Users\me\AppData\Local\Discord\app-1.0.9180\Discord.exe", "Discord"),
        program(r"C:\Tools\viewer.exe", "Photos"),
    ]
}

/// The Games page with Add a game open, the recorder there and listing `programs`.
fn dialog(scratch: &Scratch, programs: &[RunningProgram]) -> Harness<'static, State> {
    dialog_with(scratch, Vec::new(), programs)
}

/// [`dialog`] with the recorder remembering `detected`.
fn dialog_with(
    scratch: &Scratch,
    detected: Vec<DetectedGame>,
    programs: &[RunningProgram],
) -> Harness<'static, State> {
    let mut harness = harness(scratch, super::own::settings(), AREA);
    show_page(&mut harness, Page::Games);
    harness.state_mut().page_mut().on_notice(&Notice::DetectedGames(detected));
    harness.run_settled();
    press(&mut harness, Role::Button, add::TITLE);
    harness.run_settled();
    harness.state_mut().page_mut().on_notice(&Notice::RunningPrograms(programs.to_vec()));
    harness.run_settled();
    harness
}

fn sent_programs(harness: &Harness<'_, State>) -> Vec<PathBuf> {
    let sent = harness.state().link.sent.borrow();
    sent.iter()
        .filter_map(|command| match command {
            Command::AddGame { path } => Some(path.clone()),
            _ => None,
        })
        .collect()
}

fn is_disabled(harness: &Harness<'_, State>, label: &str) -> bool {
    harness.get_by_role_and_label(Role::Button, label).accesskit_node().is_disabled()
}

/// The first program stands in the spotlight over "Also running", the others under it in the
/// recorder's order with their own Add; Add from the spotlight and from a compact row each send
/// their program's file, and while one waits every Add is disabled and its line says so.
#[test]
fn the_program_that_draws_the_most_stands_in_the_spotlight_and_the_others_below() {
    let scratch = Scratch::new("running-spotlight");
    let programs = four();
    let mut harness = dialog(&scratch, &programs);
    let label = |harness: &Harness<'_, State>, text: &str| rect_of(harness, Role::Label, text);
    let add = |harness: &Harness<'_, State>, name: &str| {
        rect_of(harness, Role::Button, &format!("Add {name}"))
    };
    // The spotlight: its name, its folder whole, the tag and one Add, above "Also running".
    let also = label(&harness, ALSO_RUNNING);
    assert!(label(&harness, "Celeste").bottom() <= also.top(), "the name over the list");
    assert!(shows(&harness, r"D:\Games\Celeste"), "its folder");
    assert!(label(&harness, DRAWS_MOST).bottom() <= also.top(), "the tag in the spotlight");
    assert!(add(&harness, "Celeste").bottom() <= also.top(), "its Add in the spotlight");
    assert_eq!(harness.query_all_by_label(DRAWS_MOST).count(), 1, "only the first");
    // The others in the recorder's order, each with its file name and its own Add.
    let tops: Vec<f32> =
        ["Blender 4.3", "Discord", "Photos"].iter().map(|name| add(&harness, name).top()).collect();
    assert!(tops[0] >= also.bottom() && tops.is_sorted(), "under Also running in order: {tops:?}");
    assert!(shows(&harness, "blender.exe") && shows(&harness, "viewer.exe"), "file names");
    // Add from the spotlight sends its file; every Add waits for the answer.
    press(&mut harness, Role::Button, "Add Celeste");
    harness.run_settled();
    assert_eq!(sent_programs(&harness), [programs[0].path.clone()]);
    assert!(shows(&harness, WAITING), "the spotlight's line says it waits");
    for name in ["Celeste", "Blender 4.3", "Discord", "Photos"] {
        assert!(is_disabled(&harness, &format!("Add {name}")), "Add {name} waits");
    }
    // The recorder refuses it: the reason under the card, and a compact row's Add sends its file.
    let refused = Notice::CommandFailed {
        what: add::command().to_owned(),
        reason: "Celeste.exe is not a game.".to_owned(),
    };
    harness.state_mut().page_mut().on_notice(&refused);
    harness.run_settled();
    assert!(shows(&harness, "Celeste.exe is not a game."), "the failure under the card");
    assert!(!is_disabled(&harness, "Add Discord"));
    press(&mut harness, Role::Button, "Add Discord");
    harness.run_settled();
    assert_eq!(sent_programs(&harness), [programs[0].path.clone(), programs[2].path.clone()]);
    let discord = add(&harness, "Discord");
    let waits = harness
        .query_all_by_role(Role::Label)
        .find(|node| node.accesskit_node().value().as_deref() == Some(WAITING))
        .expect("the waiting line");
    assert!((waits.rect().center().y - discord.center().y).abs() < 1.0, "in Discord's row");
    assert!(shows(&harness, r"D:\Games\Celeste"), "the spotlight shows its folder again");
}

/// With one program the spotlight stands alone: no "Also running".
#[test]
fn one_running_program_shows_only_the_spotlight() {
    let scratch = Scratch::new("running-one");
    let programs = vec![program(r"D:\Games\Celeste\Celeste.exe", "Celeste")];
    let mut harness = dialog(&scratch, &programs);
    assert!(shows(&harness, DRAWS_MOST), "the spotlight");
    assert!(harness.query_by_label(ALSO_RUNNING).is_none(), "no list under it");
    press(&mut harness, Role::Button, "Add Celeste");
    harness.run_settled();
    assert_eq!(sent_programs(&harness), [programs[0].path.clone()]);
}

/// larp, a game the user switched off, as the recorder remembers it.
fn larp_off() -> DetectedGame {
    DetectedGame {
        id: GameId::new("larp"),
        name: "Americas | larp".to_owned(),
        found: Discovery::Evidence,
        executables: vec!["larp.exe".to_owned()],
        first_seen: WallTime::from_unix_millis(1),
        last_seen: WallTime::from_unix_millis(2),
        record: false,
        judged: true,
        misses: 0,
    }
}

/// Larp draws the most, but the user had switched it off. It still stands in the spotlight,
/// recognized and not recorded, and Record sends its file, which records it again; Counter-Strike
/// 2, which records and is on the gallery, shows recognized with Open, which opens its page. "No
/// program draws" never shows.
#[test]
fn a_recognized_game_stays_in_the_list_with_record_or_open() {
    let scratch = Scratch::new("running-known");
    let programs = vec![
        program(r"D:\Games\larp\larp.exe", "Americas | larp 52 fps"),
        program(r"C:\Steam\steamapps\common\Counter-Strike Global Offensive\cs2.exe", "CS2"),
        program(r"D:\Games\Celeste\Celeste.exe", "Celeste"),
    ];
    let mut harness = dialog_with(&scratch, vec![larp_off()], &programs);
    assert!(!shows(&harness, add::NONE_RUNNING), "a program draws");
    let also = rect_of(&harness, Role::Label, ALSO_RUNNING);
    let record = rect_of(&harness, Role::Button, "Record Americas | larp 52 fps");
    assert!(record.bottom() <= also.top(), "Record in the spotlight");
    let tag = rect_of(&harness, Role::Label, "Recognized as a game, not recorded");
    assert!(tag.bottom() <= also.top(), "the spotlight says it is recognized");
    assert!(harness.query_by_label(DRAWS_MOST).is_none(), "no tag of a new program");
    let open = rect_of(&harness, Role::Button, "Open CS2");
    assert!(open.top() >= also.bottom(), "Counter-Strike 2 under Also running");
    assert!(shows(&harness, "Recognized as a game, records"), "in its file name's place");
    assert!(harness.query_by_role_and_label(Role::Button, "Add Celeste").is_some());
    press(&mut harness, Role::Button, "Record Americas | larp 52 fps");
    harness.run_settled();
    assert_eq!(sent_programs(&harness), [programs[0].path.clone()], "its file, as Add sends it");
    assert!(shows(&harness, WAITING), "its line says it waits");
    let refused = Notice::CommandFailed { what: add::command().to_owned(), reason: "x".to_owned() };
    harness.state_mut().page_mut().on_notice(&refused);
    harness.run_settled();
    press(&mut harness, Role::Button, "Open CS2");
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Button, add::CLOSE).is_none(), "closed");
    assert!(harness.query_by_role_and_label(Role::Link, "Back to Games").is_some(), "its page");
    assert_eq!(sent_programs(&harness), [programs[0].path.clone()], "Open sends nothing");
}

/// Saves `name` when `BSP_SHOTS` names a folder, once the programs' icons are read.
fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    assert!(writes_end(harness), "the icons' reads end");
    harness.run_settled();
    let picture = shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

/// The screenshots of the card (`BSP_SHOTS`), with programs of this machine so their icons show:
/// four programs, and one.
#[test]
#[ignore = "shots only: run with BSP_SHOTS set and --ignored (rule ui, Acceptance)"]
fn the_shots_of_the_running_now_card() {
    let scratch = Scratch::new("running-shots");
    let programs = vec![
        program(r"C:\Windows\explorer.exe", "File Explorer"),
        program(r"C:\Windows\System32\notepad.exe", "Notepad"),
        program(r"C:\Windows\regedit.exe", "Registry Editor"),
        program(r"C:\Windows\System32\Taskmgr.exe", "Task Manager"),
    ];
    let mut harness = dialog(&scratch, &programs);
    shot(&mut harness, "add-game-running-spotlight-four");
    // One harness for both: a second one's renderer in the same test ends the process with an
    // access violation.
    let one = Notice::RunningPrograms(programs[..1].to_vec());
    harness.state_mut().page_mut().on_notice(&one);
    shot(&mut harness, "add-game-running-spotlight-one");
    // A recognized game the user switched off in the spotlight, one that records below it.
    let off = DetectedGame {
        executables: vec!["explorer.exe".to_owned()],
        name: "File Explorer".to_owned(),
        ..larp_off()
    };
    let on = DetectedGame {
        id: GameId::new("notepad"),
        executables: vec!["notepad.exe".to_owned()],
        name: "Notepad".to_owned(),
        record: true,
        ..larp_off()
    };
    harness.state_mut().page_mut().on_notice(&Notice::DetectedGames(vec![off, on]));
    harness.state_mut().page_mut().on_notice(&Notice::RunningPrograms(programs));
    shot(&mut harness, "add-game-running-spotlight-recognized");
}
