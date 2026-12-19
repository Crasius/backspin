//! Walkthroughs of the input rows: "Record input", "Keys to record" with its board and "Record
//! press depth" write the settings file, for all games and as a game's own values; the press depth
//! row says each state of the keyboard the recorder found; the input overlay's rows set the default
//! for all games and a game's own look. The shots are saved with `BSP_SHOTS` set.

use bsp_ipc::{Command, Notice};
use bsp_model::clip::overlay::{KeyPos, KeySet, KeysPreset, KeysStyle, MousePreset, MouseStyle};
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
const OWN_LOOK: &str = "Own look for this game";

/// Clicks the button `name` of the open board and lets the page save.
fn board_button(harness: &mut Harness<'_, State>, name: &str) {
    harness.get_by_role_and_label(Role::Button, name).click();
    harness.run_settled();
    settle(harness);
}

fn open_board(harness: &mut Harness<'_, State>) {
    press(harness, Role::Button, EDIT);
    harness.run_settled();
    assert!(is_board_open(harness), "Edit opens the board");
}

fn is_board_open(harness: &Harness<'_, State>) -> bool {
    harness.query_by_role_and_label(Role::Heading, TITLE).is_some()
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
    assert_eq!(second(&harness, DEPTH).as_deref(), Some(DEPTH_OFF));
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
    board_button(&mut harness, NONE);
    assert_eq!(saved(&scratch).recording.input_keys, KeySet::EMPTY);
    assert!(shows(&harness, "No key is recorded: the mouse alone."));
    assert!(shows(&harness, "Mouse only"), "the row says so");
    assert!(saved(&scratch).recording.input, "the mouse is still recorded");
    board_button(&mut harness, LEFT_HAND);
    assert_eq!(saved(&scratch).recording.input_keys, KeySet::LEFT_HAND);

    // Done and Escape close it.
    board_button(&mut harness, DONE);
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
    assert_eq!(second(&harness, DEPTH).as_deref(), Some(note::OWN));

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
    board_button(&mut harness, DONE);
    assert_eq!(second(&harness, KEYS).as_deref(), Some(note::OWN));
    set(&mut harness, Role::Button, "Reset Keys to record");
    settle(&mut harness);
    let file = saved(&scratch);
    assert_eq!(file.for_game(&cs2()).recording.input_keys, KeySet::LEFT_HAND);
    assert!(!file.per_game.is_overridden(&cs2(), GameField::InputKeys));
}

#[test]
fn the_press_depth_row_says_each_state_of_the_keyboard() {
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
    let states = [
        AnalogState::Ready,
        AnalogState::Live,
        AnalogState::SilentWithoutSynapse,
        AnalogState::Silent,
        AnalogState::Held,
        AnalogState::AskedOnly,
        AnalogState::NotRead,
    ];
    for state in states {
        let keyboard = AnalogKeyboard { name: "Wooting 60HE".to_owned(), state };
        let line = format!("{}.", keyboard.line());
        tell(&mut harness, vec![keyboard]);
        assert_eq!(second(&harness, DEPTH), Some(line), "{state:?}");
    }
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

#[test]
fn the_overlay_rows_set_the_default_for_all_games_and_a_games_own_look() {
    let scratch = Scratch::new("input-overlay");
    let mut harness = harness(&scratch, with_cs2(), AREA);
    harness.run_settled();
    assert!(harness.query_by_label(OWN_LOOK).is_none(), "a game's row only");
    let look_shown = |harness: &Harness<'_, State>, name: &str| {
        harness.get_by_role_and_label(Role::ComboBox, name).accesskit_node().value()
    };
    assert_eq!(look_shown(&harness, "Mouse").as_deref(), Some("Plate"));
    assert_eq!(look_shown(&harness, "Keys").as_deref(), Some("Fill"));

    // The default for all games.
    set(&mut harness, Role::Switch, "Show on clips");
    choose(&mut harness, "Mouse", "Ink");
    choose(&mut harness, "Keys", "Rail");
    set(&mut harness, Role::Switch, "Keys");
    settle(&mut harness);
    let default = saved(&scratch).overlay.defaults;
    assert!(default.on && default.mouse.on && !default.keys.on);
    assert_eq!(default.mouse.style, MouseStyle::Preset(MousePreset::Ink));
    assert_eq!(default.keys.style, KeysStyle::Preset(KeysPreset::Rail));
    assert!(saved(&scratch).overlay.games.is_empty(), "no game has a look of its own");
    shot(&mut harness, "settings-input-overlay");

    // A game's page shows the default until the game has a look of its own.
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    assert_eq!(look_shown(&harness, "Mouse").as_deref(), Some("Ink"));
    set(&mut harness, Role::Switch, OWN_LOOK);
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(file.overlay.game_has_own(&cs2()));
    assert_eq!(file.overlay.for_game(&cs2()), &default, "it starts as the default");
    choose(&mut harness, "Mouse", "Heat");
    settle(&mut harness);
    let file = saved(&scratch);
    assert_eq!(file.overlay.for_game(&cs2()).mouse.style, MouseStyle::Preset(MousePreset::Heat));
    assert_eq!(file.overlay.defaults, default, "the default stays");

    // The switch off: the game follows the default again.
    set(&mut harness, Role::Switch, OWN_LOOK);
    settle(&mut harness);
    assert!(!saved(&scratch).overlay.game_has_own(&cs2()));
    assert_eq!(look_shown(&harness, "Mouse").as_deref(), Some("Ink"));

    // A change on a game that follows makes the look its own.
    choose(&mut harness, "Keys", "Edge");
    settle(&mut harness);
    let file = saved(&scratch);
    assert!(file.overlay.game_has_own(&cs2()));
    assert_eq!(file.overlay.for_game(&cs2()).keys.style, KeysStyle::Preset(KeysPreset::Edge));
    assert_eq!(file.overlay.defaults, default);

    // The editor's "Applies to" writes the same overlays; a look of single values is "Custom".
    let mut overlay = file.overlay;
    overlay.defaults.keys.style = KeysStyle::Custom(KeysPreset::Fill.look());
    harness.state_mut().page_mut().set_overlay(overlay.clone(), 0.0);
    settle(&mut harness);
    assert_eq!(saved(&scratch).overlay, overlay);
    show_page(&mut harness, Page::Recording);
    assert_eq!(look_shown(&harness, "Keys").as_deref(), Some("Custom"));
    assert_eq!(look_shown(&harness, "Mouse").as_deref(), Some("Ink"));
}
