//! The rail: open and close, picking, the switch for sub-collections, create and rename, moves
//! by keyboard and drag, clips dropped on a row, clips dragged out of the window, the delete
//! question, the idle frame.

use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_library::Action;
use ui_theme::test_support::repaint_sources;

use super::{
    BOARD, held_by, is_picked, named, on_disk, open, picked, rail, rail_state, row, typing, wall,
};
use crate::support::{App, Scratch, card_rect, settle};

/// Presses at `from`, moves in steps to `to` and lets go there, a frame per step, so egui sees
/// a drag and the target its hover before the release.
fn drag(harness: &mut Harness<'_, App>, from: Pos2, to: Pos2) {
    harness.hover_at(from);
    harness.drag_at(from);
    harness.step();
    for step in 1..=6 {
        let t = f32::from(u8::try_from(step).unwrap()) / 6.0;
        harness.hover_at(from + (to - from) * t);
        harness.step();
    }
    harness.step();
    harness.drop_at(to);
    settle(harness);
}

fn warnings(harness: &Harness<'_, App>) -> Vec<String> {
    harness.state().toasts.standing().map(|toast| toast.text().to_owned()).collect()
}

#[test]
fn ctrl_b_opens_and_closes_the_rail_and_the_pick_stays() {
    let scratch = Scratch::new("rail-open");
    let (mut harness, shelf) = open(&scratch, BOARD);
    assert_eq!(
        rail(&harness),
        [
            "All clips, 12",
            "Highlights, 8 clips",
            "Aces, 5 clips",
            "Clutches, 2 clips",
            "For video, 1 clip",
            "Raw, 1 clip",
            "Funny, 0 clips",
        ],
        "the tree in its order, each count with its sub-collections'"
    );
    row(&harness, "Highlights").click();
    settle(&mut harness);
    assert_eq!(picked(&harness), Some(shelf.highlights));
    assert_eq!(wall(&harness), [1, 2, 3, 4, 5, 9, 10, 11], "its own clip and its subs'");
    let switch = harness.get_by_role_and_label(Role::Switch, "Include sub-collections");
    switch.click();
    settle(&mut harness);
    assert_eq!(wall(&harness), [11], "without the sub-collections only its own clip");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    settle(&mut harness);
    assert!(rail(&harness).is_empty(), "Ctrl+B closes the rail");
    assert_eq!(wall(&harness), [11], "the wall keeps the pick and the switch");
    assert!(harness.query_by_label("Show collections (Ctrl+B)").is_some(), "the head offers it");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
    settle(&mut harness);
    assert!(is_picked(&harness, "Highlights"), "the rail shows the pick");
    let (is_open, without_subs) = rail_state(&harness);
    assert!(is_open, "the app keeps the open rail");
    assert_eq!(without_subs, [shelf.highlights], "and the switch per collection");
    row(&harness, "All clips").click();
    settle(&mut harness);
    assert_eq!(wall(&harness).len(), 12, "All clips shows every clip");
}

#[test]
fn a_new_collection_and_a_sub_collection_are_named_in_place() {
    let scratch = Scratch::new("rail-create");
    let (mut harness, _shelf) = open(&scratch, BOARD);
    harness.get_by_label("New collection (Ctrl+N)").click();
    harness.run();
    let field = typing(&harness);
    assert!(field.is_focused(), "the new row's name field has the keyboard");
    field.type_text("Montage");
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert!(rail(&harness).contains(&"Montage, 0 clips".to_owned()), "{:?}", rail(&harness));
    let montage = named(&on_disk(&scratch), "Montage");
    assert_eq!(picked(&harness), Some(montage), "the new collection shows");
    harness.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::N);
    harness.run();
    typing(&harness).type_text("Nov");
    harness.key_press(Key::Enter);
    settle(&mut harness);
    let saved = on_disk(&scratch);
    let nov = named(&saved, "Nov");
    assert_eq!(saved.get(nov).unwrap().parent(), Some(montage), "Ctrl+Shift+N nests it");
    row(&harness, "Nov").focus();
    harness.key_press(Key::F2);
    harness.run();
    typing(&harness).type_text(" cut");
    harness.key_press(Key::Escape);
    settle(&mut harness);
    assert!(on_disk(&scratch).get(nov).is_some_and(|held| held.name() == "Nov"), "Escape keeps it");
    harness.key_press(Key::F2);
    harness.run();
    typing(&harness).type_text("Highlights");
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(on_disk(&scratch).get(nov).unwrap().name(), "Highlights", "a name per parent");
    assert!(warnings(&harness).is_empty(), "nothing refused: {:?}", warnings(&harness));
}

#[test]
fn alt_arrows_reorder_and_reparent_and_a_cycle_is_refused_with_its_reason() {
    let scratch = Scratch::new("rail-move");
    let (mut harness, shelf) = open(&scratch, BOARD);
    row(&harness, "Funny").focus();
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    settle(&mut harness);
    let roots = |scratch: &Scratch| {
        let saved = on_disk(scratch);
        saved.children(None).map(|held| held.name().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(roots(&scratch), ["Highlights", "Funny", "For video"], "Alt+Up");
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowRight);
    settle(&mut harness);
    assert_eq!(on_disk(&scratch).get(shelf.funny).unwrap().parent(), Some(shelf.highlights));
    harness.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    settle(&mut harness);
    assert_eq!(roots(&scratch), ["Highlights", "Funny", "For video"], "Alt+Left lifts it out");
    assert!(row(&harness, "Funny").is_focused(), "the moved row keeps the keyboard");
    harness.key_press(Key::ArrowDown);
    harness.run();
    assert!(row(&harness, "For video").is_focused(), "Down walks the rows");

    let from = row(&harness, "Highlights").rect().center();
    let into = row(&harness, "Aces").rect().center();
    drag(&mut harness, from, into);
    let cycle = "A collection cannot go inside itself or one of its own sub-collections.";
    assert!(warnings(&harness).iter().any(|text| text == cycle), "{:?}", warnings(&harness));
    assert_eq!(on_disk(&scratch).get(shelf.highlights).unwrap().parent(), None, "nothing moved");

    assert_eq!(on_disk(&scratch).get(shelf.raw).unwrap().parent(), Some(shelf.for_video));
    let from = row(&harness, "Raw").rect().center();
    let into = row(&harness, "Funny").rect().center();
    drag(&mut harness, from, into);
    assert_eq!(on_disk(&scratch).get(shelf.raw).unwrap().parent(), Some(shelf.funny));
}

#[test]
fn clips_dropped_on_a_row_join_its_collection() {
    let scratch = Scratch::new("rail-drop");
    let (mut harness, shelf) = open(&scratch, BOARD);
    let from = card_rect(&harness, 7).center() + vec2(0.0, 20.0);
    let into = row(&harness, "Funny").rect().center();
    drag(&mut harness, from, into);
    assert_eq!(held_by(&harness, 7), [shelf.funny], "the dragged tile joins Funny");
    assert!(rail(&harness).contains(&"Funny, 1 clip".to_owned()), "{:?}", rail(&harness));
    let saved = on_disk(&scratch);
    assert!(saved.get(shelf.funny).unwrap().used().is_some(), "and Funny counts as used");
}

/// Selected tiles dragged past the window's edge: the page lets go of its own drag and hands the
/// selection's videos to the app as one file drag, in the order Copy file hands them over; brought
/// back and dropped on a row, nothing joins it.
#[test]
fn tiles_dragged_out_of_the_window_become_one_file_drag_of_their_videos() {
    let scratch = Scratch::new("rail-drag-out");
    let (mut harness, shelf) = open(&scratch, BOARD);
    for id in [9, 7] {
        harness.get_by_label_contains(&format!("Round {id},")).click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
    harness.get_by_label_contains("Round 7,").focus();
    harness.run();
    harness.state_mut().take_actions();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    let copied = harness.state_mut().take_edits();
    let Some(Action::CopyFiles(videos)) = copied.first() else { panic!("{copied:?}") };
    assert_eq!(videos.len(), 2, "the selection's videos");

    let from = card_rect(&harness, 7).center() + vec2(0.0, 20.0);
    let outside = Pos2::new(harness.ctx.content_rect().right() + 40.0, from.y);
    harness.hover_at(from);
    harness.drag_at(from);
    harness.step();
    for step in 1..=6 {
        let t = f32::from(u8::try_from(step).unwrap()) / 6.0;
        harness.hover_at(from + (outside - from) * t);
        harness.step();
    }
    let into = row(&harness, "Funny").rect().center();
    harness.hover_at(into);
    harness.step();
    harness.drop_at(into);
    settle(&mut harness);
    let drags: Vec<Action> = harness
        .state_mut()
        .take_edits()
        .into_iter()
        .filter(|action| matches!(action, Action::DragFiles(_)))
        .collect();
    assert_eq!(drags, [Action::DragFiles(videos.clone())], "one file drag, as Copy file's");
    for id in [7, 9] {
        let held = held_by(&harness, id);
        assert!(!held.contains(&shelf.funny), "the page's drag ended outside: no drop");
    }
    assert!(rail(&harness).contains(&"Funny, 0 clips".to_owned()), "{:?}", rail(&harness));
}

#[test]
fn a_delete_asks_once_names_the_sub_collections_and_keeps_the_clips() {
    let scratch = Scratch::new("rail-delete");
    let (mut harness, shelf) = open(&scratch, BOARD);
    row(&harness, "Highlights").focus();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(harness.query_by_label("Delete \u{201c}Highlights\u{201d}?").is_some());
    assert!(harness.get_by_role_and_label(Role::Button, "Cancel").is_focused(), "Cancel first");
    harness.key_press(Key::Escape);
    settle(&mut harness);
    assert!(on_disk(&scratch).get(shelf.highlights).is_some(), "Escape keeps it");
    row(&harness, "Highlights").focus();
    harness.key_press(Key::Delete);
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Delete collection").click();
    settle(&mut harness);
    let saved = on_disk(&scratch);
    for gone in [shelf.highlights, shelf.aces, shelf.clutches] {
        assert!(!saved.contains(gone), "the collection and its sub-collections go");
    }
    assert_eq!(rail(&harness)[0], "All clips, 12", "every clip stays");
    assert_eq!(harness.state().library.entries().len(), 12);
}

#[test]
fn a_page_with_the_rail_and_a_picked_collection_rests() {
    let scratch = Scratch::new("rail-idle");
    let (mut harness, _shelf) = open(&scratch, BOARD);
    row(&harness, "Aces").click();
    settle(&mut harness);
    harness.remove_cursor();
    harness.run();
    harness.step();
    assert_eq!(repaint_sources(&harness.ctx), Vec::<String>::new(), "idle with the rail open");
}
