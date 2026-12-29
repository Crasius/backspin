//! Walkthroughs of the input rows: "Record input", "Keys to record" with its board and "Record
//! press depth" write the settings file, for all games and as a game's own values; the press depth
//! row says what the recorder found of the keyboards. The shots are saved with `BSP_SHOTS` set.

use bsp_ipc::{Command, Notice};
use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::control::{AnalogKeyboard, AnalogState};
use bsp_model::settings::{GameField, Settings};
use egui::accesskit::Role;
use egui::{Key, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::Settle as _;
use super::own::{cs2, open_tab, second, set, settings as with_cs2};
use super::{Scratch, State, choose, harness, press, saved, settle, show_page, shows};
use crate::Page;
use crate::ui::bind::input::{DEPTH_OFF, DONE, EDIT, LEFT_HAND, NONE, TITLE};
use crate::ui::game::note;

const AREA: Vec2 = vec2(1228.0, 916.0);
const INPUT: &str = "Record input";
const KEYS: &str = "Keys to record";
const DEPTH: &str = "Record press depth";

/// Clicks the button `name` of the open board and lets the page save.
fn board_button(harness: &mut Harness<'_, State>, name: &str) {
    harness.get_by_role_and_label(Role::Button, name).click();
    harness.run_settled();
    settle(harness);
}

fn open_board(harness: &mut Harness<'_, State>) {
    press(harness, Role::Button, EDIT.get());
    harness.run_settled();
    assert!(is_board_open(harness), "Edit opens the board");
}

fn is_board_open(harness: &Harness<'_, State>) -> bool {
    harness.query_by_role_and_label(Role::Heading, TITLE.get()).is_some()
}

/// How often the page asked the recorder for its keyboards with analog keys.
fn asked(harness: &Harness<'_, State>) -> usize {
    let sent = harness.state().link.sent.borrow();
    sent.iter().filter(|command| matches!(command, Command::ListAnalogKeyboards)).count()
}

fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let picture = shots::save(harness, name);
    assert!(picture.is_ok(), "{name}: {picture:?}");
}

#[test]
fn the_input_rows_write_their_switches_and_the_capture_set() {
    let scratch = Scratch::new("input-rows");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    assert_eq!(
        second(&harness, INPUT).as_deref(),
        Some("Your mouse movement and key presses, beside each clip.")
    );
    assert_eq!(
        second(&harness, KEYS).as_deref(),
        Some("Only while the game is in front, and never while you type.")
    );
    assert!(shows(&harness, "26 keys"), "the default capture set");
    shot(&mut harness, "settings-input");

    // The two switches.
    set(&mut harness, Role::Switch, DEPTH);
    settle(&mut harness);
    assert!(!saved(&scratch).recording.input_depth);
    set(&mut harness, Role::Switch, INPUT);
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(!file.recording.input, "one switch for the mouse and the keys");
    assert_eq!(file.recording.input_keys, KeySet::LEFT_HAND, "the keys stay for the next time");

    // Without input there is no depth to record: the row is off and says why.
    assert_eq!(second(&harness, DEPTH).as_deref(), Some(DEPTH_OFF.get()));
    assert!(harness.get_by_role_and_label(Role::Switch, DEPTH).accesskit_node().is_disabled());
    set(&mut harness, Role::Switch, INPUT);
    set(&mut harness, Role::Switch, DEPTH);
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(file.recording.input && file.recording.input_depth);

    // The board: a click takes a key out of the set or into it, and saves at once.
    open_board(&mut harness);
    assert!(shows(&harness, "26 keys are recorded."));
    shot(&mut harness, "settings-keys-to-record");
    board_button(&mut harness, "W");
    let keys = saved(&scratch).recording.input_keys;
    assert!(!keys.contains(KeyPos::W) && keys.len() == 25, "W left out: {keys:?}");
    assert!(shows(&harness, "25 keys are recorded.") && shows(&harness, "25 keys"));
    let p = KeyPos::new(0x19, false);
    board_button(&mut harness, "P");
    let keys = saved(&scratch).recording.input_keys;
    assert!(keys.contains(p) && keys.len() == 26, "P taken in: {keys:?}");

    // "None" records the mouse alone, "Left hand" puts the default set back.
    board_button(&mut harness, NONE.get());
    assert_eq!(saved(&scratch).recording.input_keys, KeySet::EMPTY);
    assert!(shows(&harness, "No key is recorded: the mouse alone."));
    assert!(shows(&harness, "Mouse only"), "the row says so");
    assert!(saved(&scratch).recording.input, "the mouse is still recorded");
    board_button(&mut harness, LEFT_HAND.get());
    assert_eq!(saved(&scratch).recording.input_keys, KeySet::LEFT_HAND);

    // Done and Escape close it.
    board_button(&mut harness, DONE.get());
    assert!(!is_board_open(&harness));
    open_board(&mut harness);
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(!is_board_open(&harness), "Escape closes the board");
    assert_eq!(saved(&scratch).recording.input_keys, KeySet::LEFT_HAND);
}

#[test]
fn a_game_has_its_own_input_switches_and_keys() {
    let scratch = Scratch::new("input-own");
    let mut harness = harness(&scratch, with_cs2(), AREA);
    harness.run_settled();
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert_eq!(second(&harness, DEPTH), None, "a row that follows the defaults says nothing");

    set(&mut harness, Role::Switch, DEPTH);
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(file.recording.input_depth, "the value of all games stays");
    assert!(!file.for_game(&cs2()).recording.input_depth);
    assert!(file.per_game.is_overridden(&cs2(), GameField::InputDepth));
    assert_eq!(second(&harness, DEPTH).as_deref(), Some(note::OWN.get()));

    set(&mut harness, Role::Switch, INPUT);
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(file.recording.input && !file.for_game(&cs2()).recording.input);
    set(&mut harness, Role::Button, "Reset Record input");
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(file.for_game(&cs2()).recording.input, "it follows the defaults again");
    assert!(!file.per_game.is_overridden(&cs2(), GameField::Input));

    // The board edits the game's keys.
    open_board(&mut harness);
    board_button(&mut harness, "W");
    let file = saved(&scratch);
    assert_eq!(file.recording.input_keys, KeySet::LEFT_HAND, "the keys of all games stay");
    let own = file.for_game(&cs2()).recording.input_keys;
    assert!(!own.contains(KeyPos::W) && own.len() == 25, "{own:?}");
    assert!(file.per_game.is_overridden(&cs2(), GameField::InputKeys));
    board_button(&mut harness, DONE.get());
    assert_eq!(second(&harness, KEYS).as_deref(), Some(note::OWN.get()));
    set(&mut harness, Role::Button, "Reset Keys to record");
    settle(&mut harness);
    let file = saved(&scratch);
    assert_eq!(file.for_game(&cs2()).recording.input_keys, KeySet::LEFT_HAND);
    assert!(!file.per_game.is_overridden(&cs2(), GameField::InputKeys));
}

#[test]
fn the_press_depth_row_says_what_the_recorder_told_of_the_keyboards() {
    let scratch = Scratch::new("input-keyboards");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    assert_eq!(asked(&harness), 1, "asked once when Recording shows");
    assert_eq!(second(&harness, DEPTH).as_deref(), Some("For keyboards with analog keys."));

    let tell = |harness: &mut Harness<'_, State>, found: Vec<AnalogKeyboard>| {
        harness.state_mut().page_mut().on_notice(&Notice::AnalogKeyboards(found));
        harness.run_settled();
    };
    tell(&mut harness, Vec::new());
    assert_eq!(second(&harness, DEPTH).as_deref(), Some("No keyboard with analog keys found."));
    let keyboard = AnalogKeyboard { name: "Wooting 60HE".to_owned(), state: AnalogState::NotRead };
    let line = format!("{}.", keyboard.line());
    tell(&mut harness, vec![keyboard]);
    assert_eq!(second(&harness, DEPTH), Some(line));
    shot(&mut harness, "settings-press-depth-line");

    // Two keyboards: the one the recorder reads comes first.
    let board = |name: &str, state| AnalogKeyboard { name: name.to_owned(), state };
    tell(
        &mut harness,
        vec![board("Huntsman V3", AnalogState::NotRead), board("Wooting 60HE", AnalogState::Live)],
    );
    assert_eq!(
        second(&harness, DEPTH).as_deref(),
        Some(
            "Wooting 60HE: recording press depth. Huntsman V3 found. Backspin reads one \
             keyboard with analog keys."
        )
    );
    assert_eq!(asked(&harness), 1, "the recorder tells every change by itself");

    // A recorder that came back is asked again, and what the old one told is gone.
    harness.state_mut().page_mut().recorder_gone();
    harness.state_mut().page_mut().request_lists();
    harness.run_settled();
    assert_eq!(asked(&harness), 2);
    assert_eq!(second(&harness, DEPTH).as_deref(), Some("For keyboards with analog keys."));
}
