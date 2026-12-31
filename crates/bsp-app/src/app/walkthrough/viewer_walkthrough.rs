//! The Viewer in the app: a click on a card opens it as an overlay over a library that stays drawn
//! under it, keeps its rects while it opens, stands and closes (UL-10) and takes neither the
//! pointer nor the keys; the chevrons and Left and Right follow the library's filtered order and
//! stop at its ends with the reason; Close, Escape and a click on the scrim return to the library
//! with its focus; Trim opens on the same clip without a new decoder and with the same listening
//! level, and its back button returns to the overlay, as leaving full screen does; Delete sends the
//! clip through the stage's delete path and shows the next one, and the last one closes the Viewer;
//! Copy (Ctrl+C) puts the file itself on the clipboard, as the library's Copy file does. With
//! `BSP_SHOTS` set the overlay is shot in both themes at a large and the smallest window.

use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::Mode;
use ui_library::logic::filter::Filter;
use ui_player::PlayerState;
use ui_theme::test_support::{repaint_sources, shots};
use ui_theme::theme::{motion, tokens};

use super::file::Collections;
use super::organised::collections_of;
use super::{Clip, Stage, WINDOW, World, clips};
use crate::app::App;
use crate::app::nav::Page;
use crate::app::ui_state::UiState;

/// Clicks the card of round `id` and waits until the viewer shows its first frame.
pub fn open_viewer(stage: &mut Stage, id: u128) {
    stage.harness.get_by_label_contains(&format!("Round {id},")).click();
    viewer_shown(stage);
}

/// Waits until the open viewer shows its clip's first frame.
pub fn viewer_shown(stage: &mut Stage) {
    let shows = |app: &App| {
        let editor = app.stage.editor();
        app.stage.is_open()
            && editor.mode() == Mode::Viewer
            && editor.player().shown().is_some()
            && editor.frame_count().is_some()
    };
    stage.until("the viewer's first frame", shows);
    stage.settle();
}

/// The clip the stage holds.
fn open_clip(stage: &Stage) -> Option<ClipId> {
    stage.harness.state().stage.editor().clip().map(|clip| clip.id)
}

/// Whether the library under the Viewer is drawn and out of the user's reach: its gear is there,
/// disabled.
fn library_lies_under(stage: &Stage) -> bool {
    let gear = stage.harness.query_by_role_and_label(Role::Button, "Settings");
    gear.is_some_and(|gear| gear.accesskit_node().is_disabled())
}

/// Whether the chevron named `name` (its tooltip) is greyed.
fn is_disabled(stage: &Stage, name: &str) -> bool {
    stage.harness.get_by_role_and_label(Role::Button, name).accesskit_node().is_disabled()
}

/// The greyed Previous button's name: why it does not act.
const NO_PREVIOUS: &str = "No previous clip: this is the first in the library.";
/// The greyed Next button's name.
const NO_NEXT: &str = "No next clip: this is the last in the library.";

/// Presses `key` and waits until the viewer shows round `id`.
fn step_to(stage: &mut Stage, key: Key, id: u128) {
    stage.harness.key_press(key);
    stage.until(&format!("round {id}"), |app| {
        app.stage.editor().clip().is_some_and(|clip| clip.id == ClipId::from_u128(id))
            && app.stage.editor().player().shown().is_some()
    });
    stage.settle();
}

/// The user's Favourites scope holds rounds 1, 3 and 5 of five: Right walks them in the page's
/// order (newest first) and stops at the last with the stage's words.
#[test]
fn a_card_opens_the_viewer_over_a_still_library_and_next_follows_the_filtered_order() {
    let world = World::new("viewer-order");
    let mut rounds: Vec<Clip> = clips::rounds(1..=5).into_iter().map(Clip::real).collect();
    for clip in rounds.iter_mut().step_by(2) {
        clip.favourite = true;
    }
    world.write_clips(&rounds);
    let favourites = Filter { favourites: true, ..Filter::default() };
    world.write_ui_state(&UiState { library: favourites, ..UiState::default() });
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let library = stage.cards();
    assert_eq!(library.len(), 3, "the favourites only");
    motion::set_reduced(&stage.harness.ctx, false);
    stage.harness.get_by_label_contains("Round 1,").click();
    stage.harness.step();
    stage.harness.step();
    assert_eq!(stage.harness.state().stage.editor().mode(), Mode::Viewer, "the Viewer opens");
    assert!(stage.has_frame(Page::Library), "while it reveals, the library stands behind it");
    assert_eq!(stage.cards(), library, "and the page behind it does not reflow (UL-10)");
    motion::set_reduced(&stage.harness.ctx, true);
    viewer_shown(&mut stage);
    assert!(library_lies_under(&stage), "the library stays under the Viewer, out of reach");
    assert_eq!(stage.cards(), library, "where it was");
    assert!(stage.harness.query_by_label("1 of 3").is_some(), "its place in the filter");
    assert!(is_disabled(&stage, NO_PREVIOUS), "the first has none before it");
    let next = "Next clip: Round 3 (Right)";
    stage.harness.get_by_role_and_label(Role::Button, next).click();
    stage.until("round 3 from the chevron", |app| {
        app.stage.editor().clip().is_some_and(|clip| clip.id == ClipId::from_u128(3))
    });
    stage.settle();
    assert!(stage.harness.query_by_label("2 of 3").is_some(), "the chevron's step");
    step_to(&mut stage, Key::ArrowLeft, 1);
    step_to(&mut stage, Key::ArrowRight, 3);
    assert!(stage.harness.query_by_label("2 of 3").is_some());
    step_to(&mut stage, Key::ArrowRight, 5);
    assert!(stage.harness.query_by_label("3 of 3").is_some(), "round 4 is no favourite");
    // The greyed chevron's name is its reason (`viewer::around::chevron`).
    assert!(is_disabled(&stage, NO_NEXT), "the last has none after it");
    stage.harness.key_press(Key::ArrowRight);
    stage.harness.step();
    assert_eq!(open_clip(&stage), Some(ClipId::from_u128(5)), "nothing past the end");
    step_to(&mut stage, Key::ArrowLeft, 3);
    stage.check_frame();
    stage.audit("Viewer in the middle of the favourites");
    stage.harness.hover_at(pos2(WINDOW.x / 2.0, tokens::SPACE_L));
    stage.harness.key_press(Key::Escape);
    stage.settle();
    assert!(!stage.harness.state().stage.is_open(), "Escape closes the Viewer");
    assert_eq!(stage.cards(), library, "the same cards in the same places");
}

#[test]
fn trim_opens_on_the_same_clip_with_the_same_player_and_its_back_button_returns() {
    let world = World::new("viewer-edit");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open_viewer(&mut stage, 1);
    stage.harness.key_press(Key::M);
    stage.harness.step();
    let opens = stage.harness.state().stage.editor().player_opens();
    stage.harness.key_press(Key::E);
    stage.until("Trim's strip", |app| {
        let editor = app.stage.editor();
        editor.mode() == Mode::Trim && editor.held_strips() > 0
    });
    stage.settle();
    let editor = stage.harness.state().stage.editor();
    assert_eq!(open_clip(&stage), Some(ClipId::from_u128(1)), "the same clip");
    assert_eq!(editor.player_opens(), opens, "no new decoder");
    assert!(editor.playback().muted, "the listening level is the same");
    assert!(stage.harness.query_by_label("Save as new clip").is_some(), "Trim's control row");
    assert!(!stage.has_frame(Page::Library), "Trim is a page: no library under it");
    stage.harness.get_by_role_and_label(Role::Button, "Back to the clip (Esc)").click();
    stage.settle();
    let app = stage.harness.state();
    assert!(app.stage.is_open() && app.stage.editor().mode() == Mode::Viewer, "back to it");
    assert!(app.stage.stands_over(), "the overlay again");
    assert_eq!(app.stage.editor().player_opens(), opens);
    assert!(library_lies_under(&stage), "over the library");
    stage.check_frame();

    // Full screen is the window's, the library not drawn; leaving it comes back to the overlay.
    stage.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    stage.settle();
    assert!(stage.harness.state().stage.editor().is_fullscreen(), "full screen");
    assert!(!stage.has_frame(Page::Library), "the picture alone");
    stage.harness.key_press(Key::Escape);
    stage.settle();
    let app = stage.harness.state();
    assert!(app.stage.stands_over(), "Escape leaves full screen for the overlay");
    assert!(library_lies_under(&stage), "over the library again");
}

/// The Viewer's own Close, the panel's.
const CLOSE: &str = "Close (Esc)";

/// The head's band stays the window's title bar under the scrim: its free space drags and the
/// caption buttons answer. Close stands at the docked panel's top right under the band, a click on
/// the scrim closes, and both return to the clip wall with its focus as it was left.
#[test]
fn close_and_a_click_on_the_scrim_return_to_the_wall_with_its_focus() {
    let world = World::new("viewer-scrim");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let (library, focused) = (stage.cards(), stage.focus());
    open_viewer(&mut stage, 1);
    let buttons = stage.caption_buttons();
    let close = stage.harness.get_by_role_and_label(Role::Button, CLOSE).rect();
    assert!(close.top() >= tokens::HEADER_HEIGHT, "under the head's band: {close:?}");
    assert!(close.right() > WINDOW.x - 4.0 * tokens::SPACE_L, "at the right: {close:?}");
    let before = pos2(buttons[0].left() - 5.0, 28.0);
    for at in [pos2(8.0, 28.0), before] {
        assert_eq!(super::hit(at), ui_base::platform::hit_test::Hit::Caption, "{at:?} drags");
    }
    stage.harness.get_by_role_and_label(Role::Button, CLOSE).click();
    stage.settle();
    assert!(!stage.harness.state().stage.is_open(), "Close closes the Viewer");
    assert_eq!(stage.page(), Page::Library, "back on the clip wall");
    assert_eq!(stage.cards(), library, "the same cards in the same places");
    assert_eq!(stage.focus(), focused, "with the focus the library had");

    open_viewer(&mut stage, 2);
    let card = stage.harness.state().stage.editor().clip().map(|clip| clip.id);
    assert_eq!(card, Some(ClipId::from_u128(2)));
    // Above the card, under the head's band: the scrim.
    click(&mut stage, pos2((WINDOW.x - 320.0) / 2.0, tokens::HEADER_HEIGHT + 10.0));
    stage.settle();
    assert!(!stage.harness.state().stage.is_open(), "a click on the scrim closes the Viewer");
    assert_eq!(stage.cards(), library, "the wall as it was");
    assert_eq!(stage.focus(), focused, "and its focus");
    stage.check_frame();
}

/// A press and a release of the primary button at `at`, each in a frame of its own.
fn click(stage: &mut Stage, at: egui::Pos2) {
    stage.harness.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        let (modifiers, button) = (egui::Modifiers::NONE, egui::PointerButton::Primary);
        stage.harness.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
        stage.harness.step();
    }
}

/// The Viewer standing still asks for no frame: the library under it rests (no hover preview,
/// no pointer), and so do the paused picture and the panel.
#[test]
fn an_idle_viewer_and_the_library_under_it_ask_for_no_frame() {
    let world = World::new("viewer-idle");
    let rounds: Vec<Clip> = clips::rounds(1..=6).into_iter().map(Clip::real).collect();
    world.write_clips(&rounds);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let card = stage.harness.get_by_label_contains("Round 3,").rect();
    open_viewer(&mut stage, 3);
    // The pointer rests where the card lies under the scrim: no hover, no preview.
    stage.harness.hover_at(card.center());
    stage.settle();
    stage.harness.step();
    assert_eq!(repaint_sources(&stage.harness.ctx), Vec::<String>::new(), "idle over the wall");
}

/// The Viewer over the library in both themes at the start size and the smallest window
/// (`BSP_SHOTS`, rule ui, Acceptance), laid out without a cut or an overlap at each.
#[test]
fn the_overlay_is_shot_in_both_themes_at_a_large_and_the_smallest_window() {
    let world = World::new("viewer-shots");
    let rounds: Vec<Clip> = clips::rounds(1..=8).into_iter().map(Clip::real).collect();
    world.write_clips(&rounds);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open_viewer(&mut stage, 5);
    let sizes = [("large", egui::vec2(1440.0, 900.0)), ("small", egui::vec2(720.0, 480.0))];
    for (size_name, size) in sizes {
        stage.harness.set_size(size);
        // The pointer rests on the scrim's corner, so no hover preview stands in the shot.
        stage.harness.hover_at(pos2(4.0, size.y - 4.0));
        stage.settle();
        stage.check_frame();
        for (theme, theme_name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            ui_theme::theme::activate(&stage.harness.ctx, theme);
            stage.settle();
            let name = format!("viewer-overlay-{size_name}-{theme_name}");
            if let Some(path) = shots::save(&stage.harness, &name).unwrap() {
                assert!(path.is_file(), "{}", path.display());
            }
        }
        ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
    }
    stage.harness.set_size(WINDOW);
    stage.settle();
    stage.audit("Viewer over the library");
}

#[test]
fn delete_in_the_viewer_shows_the_next_clip_and_the_last_clip_closes_it() {
    let world = World::new("viewer-delete");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open_viewer(&mut stage, 1);
    let first = stage.harness.state().stage.editor().clip().cloned().unwrap();
    stage.harness.key_press(Key::Delete);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    stage.until("round 2 after the delete", |app| {
        app.stage.editor().clip().is_some_and(|clip| clip.id == ClipId::from_u128(2))
            && app.stage.editor().player().shown().is_some()
    });
    stage.settle();
    assert!(!first.video_path.exists(), "the clip went through the delete path");
    let app = stage.harness.state();
    assert!(app.library.entry(first.id).is_none(), "and left the library");
    assert!(app.stage.is_open(), "the Viewer stays on the next clip");
    stage.harness.key_press(Key::Delete);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    stage.until("the Viewer closed", |app| !app.stage.is_open());
    stage.settle();
    let app = stage.harness.state();
    assert!(app.library.entries().is_empty(), "no clip left");
    assert_eq!(app.stage.editor().player().state(), PlayerState::Empty);
    stage.audit("library after the Viewer deleted its last clip");
}

/// The panel's Copy goes through the library's Copy file: the clip's file on the clipboard,
/// owned by the window (Ctrl+C gives the stage's same action, ui-editor's key walkthrough). The
/// harness's window has no `HWND`, so the toast says why it copied nothing and offers the path,
/// never the path copied as text in the file's place.
#[test]
fn copy_in_the_viewer_puts_the_file_on_the_clipboard_through_the_window() {
    let world = World::new("viewer-copy");
    world.write_clips(&[Clip::new(1).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open_viewer(&mut stage, 1);
    stage.harness.get_by_role_and_label(Role::Button, "Copy file (Ctrl+C)").click();
    stage.settle();
    let why = "The file was not copied: the window has no handle.";
    assert!(stage.harness.query_by_label(why).is_some(), "the file, through the window");
    assert!(stage.harness.query_by_label("Copy path").is_some(), "the path as the way out");
    assert!(stage.harness.query_by_label("Path copied").is_none(), "no path as text");
}

/// The Viewer's Collections: C opens the library's quick add over the Viewer, a tick adds the open
/// clip, Escape closes the popover and not the Viewer, and the row's × takes the clip out again.
/// With `BSP_SHOTS` the popover over the Viewer is shot.
#[test]
fn c_in_the_viewer_adds_the_open_clip_and_its_row_takes_it_out() {
    let world = World::new("viewer-collections");
    let rounds: Vec<Clip> = clips::rounds(1..=3).into_iter().map(Clip::real).collect();
    world.write_clips(&rounds);
    let mut held = Collections::new();
    let funny = held.create("Funny", None);
    held.save(&world.scratch.paths());
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open_viewer(&mut stage, 2);
    let clip = ClipId::from_u128(2);
    assert!(
        stage.harness.query_by_label("Find or create a collection").is_some(),
        "the side panel offers it"
    );
    stage.harness.key_press(Key::C);
    stage.settle();
    let field = stage.harness.get_by_role_and_label(Role::TextInput, "Find or create a collection");
    assert!(field.is_focused(), "the quick add has the keyboard");
    stage.harness.get_by_role_and_label(Role::CheckBox, "Funny").click();
    stage.until("the clip in Funny", |app| {
        collections_of(app, clip) == [(funny, "Funny".to_owned())]
    });
    stage.settle();
    // Regression: the view of the add-on looked where the field stands, and that took the keyboard from it.
    let field = stage.harness.get_by_role_and_label(Role::TextInput, "Find or create a collection");
    assert!(field.is_focused(), "the user types on after a tick");
    if let Some(path) = shots::save(&stage.harness, "collections-04-viewer").unwrap() {
        assert!(path.is_file(), "{}", path.display());
    }
    stage.harness.key_press(Key::Escape);
    stage.settle();
    assert!(
        stage
            .harness
            .query_by_role_and_label(Role::TextInput, "Find or create a collection")
            .is_none(),
        "Escape closes the search"
    );
    assert!(stage.harness.state().stage.is_open(), "and leaves the Viewer open");
    stage.harness.get_by_role_and_label(Role::CheckBox, "Funny").click();
    stage.until("the clip out of Funny", |app| collections_of(app, clip).is_empty());
    stage.settle();
    assert_eq!(
        stage.harness.get_by_role_and_label(Role::CheckBox, "Funny").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False),
        "the row stays for quick re-adding"
    );
    stage.harness.get_by_role_and_label(Role::Button, "Undo (Ctrl+Z)").click();
    stage.until("Funny restored", |app| collections_of(app, clip).len() == 1);
    stage.harness.key_press(Key::C);
    stage.settle();
    stage
        .harness
        .get_by_role_and_label(Role::TextInput, "Find or create a collection")
        .type_text("Funny / Finals");
    stage.harness.step();
    stage.harness.key_press(Key::Enter);
    stage.until("both collections", |app| collections_of(app, clip).len() == 2);
    stage.settle();
    let names = collections_of(stage.harness.state(), clip);
    assert!(names.iter().any(|(_, name)| name.contains("Finals")), "{names:?}");
    assert!(
        stage
            .harness
            .query_by_role_and_label(Role::TextInput, "Find or create a collection")
            .is_some()
    );
    stage.harness.get_by_role_and_label(Role::CheckBox, "Funny").click();
    stage.until("only Finals", |app| collections_of(app, clip).len() == 1);
    stage.harness.key_press(Key::Escape);
    stage.settle();
    save_organized_clip(&mut stage, clip);
}

/// The search list and Undo end with the player: it opens on the details again. Undo stays on the
/// way to the trim and back.
#[test]
fn the_player_opens_with_the_details_and_keeps_undo_over_the_trim() {
    let world = World::new("viewer-anew");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    let mut held = Collections::new();
    let funny = held.create("Funny", None);
    held.save(&world.scratch.paths());
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open_viewer(&mut stage, 2);
    stage.harness.get_by_role_and_label(Role::CheckBox, "Funny").click();
    let clip = ClipId::from_u128(2);
    stage.until("the clip in Funny", |app| {
        collections_of(app, clip) == [(funny, "Funny".to_owned())]
    });
    stage.settle();
    let stands = |stage: &Stage| {
        let search = "Find or create a collection";
        let list = stage.harness.query_by_role_and_label(Role::TextInput, search);
        let undo = stage.harness.query_by_role_and_label(Role::Button, "Undo (Ctrl+Z)");
        (list.is_some(), undo.is_some())
    };
    assert_eq!(stands(&stage), (false, true));

    stage.harness.key_press(Key::E);
    stage.until("the trim", |app| app.stage.editor().mode() == Mode::Trim);
    // Longer than a view stays open that nobody asks for (`ui_view::places`).
    stage.harness.run_steps(100);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Back to the clip (Esc)").click();
    viewer_shown(&mut stage);
    assert_eq!(stands(&stage), (false, true), "the trim is a way out and back");

    stage.harness.key_press(Key::C);
    stage.settle();
    assert_eq!(stands(&stage), (true, true));
    stage.harness.get_by_role_and_label(Role::Button, CLOSE).click();
    stage.settle();
    assert!(!stage.harness.state().stage.is_open());
    open_viewer(&mut stage, 2);
    assert_eq!(stands(&stage), (false, false), "the player starts anew");
}

/// The direct copy includes the new folder, excludes the one just removed and takes both tags.
fn save_organized_clip(stage: &mut Stage, clip: ClipId) {
    stage.harness.key_press(Key::Period);
    stage.harness.step();
    stage.harness.key_press(Key::I);
    stage.settle();
    stage.harness.get_by_role_and_label(Role::Button, "Find or create a tag").click();
    stage.settle();
    stage
        .harness
        .get_by_role_and_label(Role::TextInput, "Find or create a tag")
        .type_text("ace, clutch");
    stage.harness.step();
    stage.harness.key_press(Key::Enter);
    stage.harness.run_steps(2);
    stage.harness.get_by_role_and_label(Role::Button, "Save as new clip").click();
    stage.until("the cut in the library", |app| app.library.entries().len() == 4);
    let library = &stage.harness.state().library;
    let saved = library.entries().iter().find(|e| e.sidecar.source_clip == Some(clip)).unwrap();
    let names = collections_of(stage.harness.state(), saved.id);
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].1, "Funny / Finals");
    assert!(saved.sidecar.tags.iter().any(|tag| tag == "ace"));
    assert!(saved.sidecar.tags.iter().any(|tag| tag == "clutch"));
}
