//! The multi-selection: Ctrl and Shift clicks select in the order the filtered grid shows, the
//! keyboard selects with Space, Shift+arrows, Ctrl+A and Escape, the selection bar names its count
//! and acts on all, a delete of three clips with one held goes on for the others and names the one
//! that stayed, and the selection lasts through a refresh and ends with the page. On a selected
//! clip its menu and its keys act on every selected clip or rest.

use std::fs;

use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::Action;
use ui_theme::toasts::Severity;

use crate::support::{self, App, Clip, HeldWrites, Scratch, WINDOW, cards, settle};

/// Clips 1 to 6, newest first; 2, 3 and 5 are THE FINALS.
fn library(test: &str, writes: std::sync::Arc<HeldWrites>) -> (Scratch, Harness<'static, App>) {
    let scratch = Scratch::new(test);
    let paths = scratch.paths();
    for id in 1..=6 {
        let clip = Clip::new(id).with(&["kill"]);
        let clip = if matches!(id, 2 | 3 | 5) { clip.of("the-finals") } else { clip };
        clip.write(&paths);
    }
    let mut harness = support::harness(App::organised(&scratch, writes), WINDOW);
    settle(&mut harness);
    harness.state_mut().take_actions();
    (scratch, harness)
}

/// A pointer click on the card of `id` with `modifiers` held.
fn click(harness: &mut Harness<'_, App>, id: u128, modifiers: Modifiers) {
    harness.get_by_label_contains(&format!("Round {id},")).click_modifiers(modifiers);
    harness.run();
}

/// The clips whose cards say they are selected, in the grid's order.
fn selected(harness: &Harness<'_, App>) -> Vec<u128> {
    cards(harness)
        .iter()
        .map(|(clip, _)| clip.as_u128())
        .filter(|id| {
            let label = format!("Round {id},");
            let card = harness.get_by_label_contains(&label);
            card.accesskit_node().is_selected() == Some(true)
        })
        .collect()
}

fn search(harness: &mut Harness<'_, App>, text: &str) {
    harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
    harness.run();
    harness.get_by_role(Role::TextInput).type_text(text);
    settle(harness);
}

#[test]
fn ctrl_and_shift_clicks_select_in_the_order_the_filtered_grid_shows() {
    let (_scratch, mut harness) = library("select-ranges", HeldWrites::open());
    search(&mut harness, "finals");
    let shown: Vec<u128> = cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert_eq!(shown, [2, 3, 5], "the filter leaves THE FINALS");
    click(&mut harness, 2, Modifiers::COMMAND);
    assert_eq!(selected(&harness), [2], "Ctrl+click toggles one");
    assert!(harness.state_mut().take_edits().is_empty(), "and opens nothing");
    click(&mut harness, 5, Modifiers::SHIFT);
    assert_eq!(
        selected(&harness),
        [2, 3, 5],
        "Shift+click runs from the anchor in the order shown"
    );
    click(&mut harness, 3, Modifiers::COMMAND);
    assert_eq!(selected(&harness), [2, 5]);
    click(&mut harness, 3, Modifiers::NONE);
    assert_eq!(selected(&harness), [2, 3, 5], "with a selection a plain click toggles");
    assert!(harness.state_mut().take_edits().is_empty(), "and opens nothing");
    // Escape from the search's field first, then from the grid.
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(selected(&harness), [0_u128; 0], "Escape clears it");
    click(&mut harness, 3, Modifiers::NONE);
    let opened = harness.state_mut().take_edits();
    assert_eq!(opened, [Action::Open(ClipId::from_u128(3))], "without one a click opens again");
}

/// Regression: from the day's best clip, which stands first and big, a Shift+click on the last tile
/// selected only the clips after the best one's time.
#[test]
fn a_range_and_shift_arrows_read_the_days_best_clip_first_as_the_wall_shows_it() {
    let scratch = Scratch::new("select-hero");
    let paths = scratch.paths();
    for id in 1..=6 {
        Clip::new(id).with(&[if id == 4 { "headshot" } else { "kill" }]).write(&paths);
    }
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    let shown: Vec<u128> = cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert_eq!(shown, [4, 1, 2, 3, 5, 6], "the headshot opens the day big");
    click(&mut harness, 4, Modifiers::COMMAND);
    click(&mut harness, 6, Modifiers::SHIFT);
    assert_eq!(selected(&harness), [4, 1, 2, 3, 5, 6], "from the big tile to the last is all");
    click(&mut harness, 2, Modifiers::SHIFT);
    assert_eq!(selected(&harness), [4, 1, 2], "and to the third tile the three first");
    harness.get_by_role_and_label(Role::Button, "Clear selection").click();
    harness.run();
    harness.get_by_label_contains("Round 4,").focus();
    harness.run();
    harness.key_press(Key::Space);
    harness.run();
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    harness.run();
    assert_eq!(selected(&harness), [4, 1], "Shift+Right goes to the tile beside the big one");
    assert!(harness.get_by_label_contains("Round 1,").is_focused());
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    harness.run();
    assert_eq!(selected(&harness), [4], "and Shift+Left back to it");
}

/// The selection checks drawn, by the clips they name.
fn checks(harness: &Harness<'_, App>) -> usize {
    harness.query_all_by_role(Role::CheckBox).count()
}

/// A lit tile has no check: a hover shows one only while Ctrl is held, and every tile shows its own
/// once anything is selected.
#[test]
fn a_hover_shows_the_check_only_with_ctrl_or_a_selection() {
    let (_scratch, mut harness) = library("select-check", HeldWrites::open());
    let card = harness.get_by_label_contains("Round 2,").rect();
    // One frame at a time: a rest would grow the overlay over the lit tile.
    harness.hover_at(card.center());
    harness.step();
    assert!(harness.query_by_label("Add to favourites (F)").is_some(), "the tile is lit");
    assert_eq!(checks(&harness), 0, "a plain hover shows no check");
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.step();
    assert_eq!(checks(&harness), 1, "Ctrl shows the lit tile's check");
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.step();
    assert_eq!(checks(&harness), 0, "and letting go hides it");
    click(&mut harness, 4, Modifiers::COMMAND);
    harness.hover_at(card.center());
    harness.step();
    assert_eq!(checks(&harness), cards(&harness).len(), "with a selection every tile has one");
}

#[test]
fn ctrl_shift_click_adds_a_range_and_the_grid_is_multi_selectable() {
    let (_scratch, mut harness) = library("select-add", HeldWrites::open());
    click(&mut harness, 1, Modifiers::COMMAND);
    click(&mut harness, 4, Modifiers::COMMAND);
    click(&mut harness, 6, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(selected(&harness), [1, 4, 5, 6], "the range from 4 is added to 1");
    let grid = harness.query_by(|node| node.role() == Role::Grid && node.is_multiselectable());
    assert!(grid.is_some(), "the grid says several can be selected");
}

#[test]
fn space_shift_arrows_ctrl_a_and_escape_select_from_the_keyboard() {
    let (_scratch, mut harness) = library("select-keys", HeldWrites::open());
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    harness.key_press(Key::Space);
    harness.run();
    assert_eq!(selected(&harness), [2], "Space selects the card with the keyboard");
    assert!(harness.state_mut().take_edits().is_empty(), "Space opens nothing");
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    harness.run();
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    harness.run();
    assert_eq!(selected(&harness), [2, 3, 4], "Shift+arrows extend from the anchor");
    let focused = harness.get_by_label_contains("Round 4,");
    assert!(focused.is_focused(), "the focus moves with the range's end");
    harness.key_press(Key::Space);
    harness.run();
    assert_eq!(selected(&harness), [2, 3], "the focused card toggles; focus and selection differ");
    assert!(harness.get_by_label_contains("Round 4,").is_focused());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run();
    assert_eq!(selected(&harness), [1, 2, 3, 4, 5, 6], "Ctrl+A selects every clip shown");
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(selected(&harness), [0_u128; 0]);
    // egui lets go of the focus on Escape too.
    harness.get_by_label_contains("Round 4,").focus();
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let opened = harness.state_mut().take_edits();
    assert_eq!(opened, [Action::Open(ClipId::from_u128(4))], "Enter still opens");
}

#[test]
fn the_selection_bar_names_its_count_and_stars_every_clip() {
    let writes = HeldWrites::open();
    let (_scratch, mut harness) = library("select-bar", writes);
    for id in [1, 3, 4] {
        click(&mut harness, id, Modifiers::COMMAND);
    }
    let count = harness.query_by(|node| {
        node.role() == Role::Heading && node.label().as_deref() == Some("3 clips selected")
    });
    assert!(count.is_some(), "the head says how many");
    assert!(harness.query_by_role(Role::TextInput).is_none(), "the bar takes the search's place");
    // One star for the selection: it adds them all, then, all starred, takes them out.
    let (add, remove) =
        ("Add the 3 clips selected to favourites", "Remove the 3 clips selected from favourites");
    for name in [add, "Delete the 3 clips selected", "Clear selection"] {
        assert!(harness.query_by_role_and_label(Role::Button, name).is_some(), "{name}");
    }
    assert!(harness.query_by_role_and_label(Role::Button, remove).is_none(), "one star");
    harness.get_by_role_and_label(Role::Button, add).click();
    harness.run();
    settle(&mut harness);
    for id in 1..=6 {
        let is_favourite = support::shown(harness.state(), id).sidecar.favourite;
        assert_eq!(is_favourite, matches!(id, 1 | 3 | 4), "clip {id}");
    }
    assert!(harness.query_by_role_and_label(Role::Button, add).is_none(), "the star turned");
    harness.get_by_role_and_label(Role::Button, remove).click();
    harness.run();
    settle(&mut harness);
    for id in [1, 3, 4] {
        assert!(!support::shown(harness.state(), id).sidecar.favourite, "clip {id} unstarred");
    }
    assert_eq!(selected(&harness), [1, 3, 4], "the selection stays for the next action");
    harness.get_by_role_and_label(Role::Button, "Clear selection").click();
    harness.run();
    assert_eq!(selected(&harness), [0_u128; 0]);
    assert!(harness.query_by_role(Role::TextInput).is_some(), "the search is back");
}

#[test]
fn a_delete_of_three_asks_once_goes_on_past_a_held_clip_and_names_it() {
    let writes = HeldWrites::open();
    writes.hold(2);
    let (_scratch, mut harness) = library("select-delete", writes);
    let size = [1, 2, 3].iter().fold(bsp_model::units::ByteSize::ZERO, |sum, id| {
        sum.saturating_add(support::shown(harness.state(), *id).size)
    });
    click(&mut harness, 1, Modifiers::COMMAND);
    click(&mut harness, 3, Modifiers::SHIFT);
    harness.get_by_role_and_label(Role::Button, "Delete the 3 clips selected").click();
    harness.run();
    assert!(harness.query_by_label("Delete 3 clips?").is_some(), "one question for all");
    let body =
        format!("The 3 clips, {size} together, are deleted permanently. This can't be undone.");
    assert!(harness.query_by_label_contains(&body).is_some(), "it names their size");
    harness.get_by_role_and_label(Role::Button, "Delete 3 clips").click();
    harness.run();
    settle(&mut harness);
    assert_eq!(support::ids(harness.state()), [2, 4, 5, 6], "the held clip stays, the rest went");
    let deleted: Vec<Action> = harness.state_mut().take_edits();
    let went = [1, 3].map(|id| Action::Delete(ClipId::from_u128(id)));
    assert_eq!(deleted, went);
    let toasts = &harness.state().toasts;
    let errors: Vec<&str> = toasts
        .standing()
        .filter(|toast| toast.severity() == Severity::Error)
        .map(ui_theme::toasts::Toast::text)
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("\u{201c}Round 2\u{201d}"), "the one that stayed by its name");
    let done: Vec<&str> = toasts
        .standing()
        .filter(|toast| toast.severity() != Severity::Error)
        .map(ui_theme::toasts::Toast::text)
        .collect();
    assert_eq!(done, ["Deleted 2 clips permanently."], "one notice for those that went");
    assert_eq!(selected(&harness), [0_u128; 0], "the delete ends the selection");
}

#[test]
fn a_delete_of_three_logs_one_summary_line_for_the_selection() {
    let (_scratch, mut harness) = library("select-delete-log", HeldWrites::open());
    click(&mut harness, 1, Modifiers::COMMAND);
    click(&mut harness, 3, Modifiers::SHIFT);
    harness.get_by_role_and_label(Role::Button, "Delete the 3 clips selected").click();
    harness.run();
    let lines = support::captured_log(|| {
        harness.get_by_role_and_label(Role::Button, "Delete 3 clips").click();
        harness.run();
        settle(&mut harness);
    });
    let summaries: Vec<&String> = lines.iter().filter(|line| line.contains("Deleting")).collect();
    assert_eq!(summaries.len(), 1, "{lines:?}");
    assert!(summaries[0].starts_with("INFO Deleting 3 clips ("), "{summaries:?}");
    assert!(summaries[0].ends_with(") for good: the user deleted them."), "{summaries:?}");
}

#[test]
fn the_selection_lasts_through_a_refresh_and_ends_with_the_page() {
    let (_scratch, mut harness) = library("select-refresh", HeldWrites::open());
    for id in [2, 4] {
        click(&mut harness, id, Modifiers::COMMAND);
    }
    harness.state_mut().refresh();
    settle(&mut harness);
    assert_eq!(selected(&harness), [2, 4], "a refresh keeps it");
    let gone = support::shown(harness.state(), 4);
    fs::remove_file(&gone.video_path).unwrap();
    fs::remove_file(&gone.sidecar_path).unwrap();
    harness.state_mut().refresh();
    settle(&mut harness);
    assert_eq!(selected(&harness), [2], "a clip that left the disk leaves the selection");
    harness.state_mut().is_away = true;
    harness.run();
    harness.state_mut().is_away = false;
    harness.run();
    assert_eq!(selected(&harness), [0_u128; 0], "another page ends it");
}

/// The menu of `id` opened with a secondary click.
fn menu_on(harness: &mut Harness<'_, App>, id: u128) {
    harness.get_by_label_contains(&format!("Round {id},")).click_secondary();
    harness.run();
}

/// Whether the menu's item `label` rests.
fn rests(harness: &Harness<'_, App>, label: &str) -> bool {
    harness.get_by_role_and_label(Role::MenuItem, label).accesskit_node().is_disabled()
}

/// An action started from the menu of one selected clip is done for every selected clip; what
/// cannot act on all of them is greyed.
#[test]
fn a_selected_clips_menu_acts_on_every_selected_clip_and_greys_the_rest() {
    let (_scratch, mut harness) = library("select-menu", HeldWrites::open());
    for id in [1, 3, 4] {
        click(&mut harness, id, Modifiers::COMMAND);
    }
    menu_on(&mut harness, 3);
    for label in ["Play", "Edit details", "Rename", "Trim"] {
        assert!(rests(&harness, label), "{label} is of one clip");
    }
    let rename = harness.get_by_role_and_label(Role::MenuItem, "Rename");
    let why = rename.accesskit_node().description();
    assert_eq!(why.as_deref(), Some("One clip at a time."), "it says why");
    assert!(rests(&harness, "Show in folder"), "1 and 4 lie in another game's folder than 3");
    for label in ["Copy 3 files", "Export 3 clips", "Delete 3 clips"] {
        assert!(!rests(&harness, label), "{label}");
    }
    harness.get_by_role_and_label(Role::MenuItem, "Favourite 3 clips").click();
    harness.run();
    settle(&mut harness);
    for id in 1..=6 {
        let is_favourite = support::shown(harness.state(), id).sidecar.favourite;
        assert_eq!(is_favourite, matches!(id, 1 | 3 | 4), "clip {id}");
    }
    assert_eq!(selected(&harness), [1, 3, 4], "the selection stays");
    // Add tag: one popover for the three, the typed tag on each.
    menu_on(&mut harness, 4);
    assert!(harness.query_by_role_and_label(Role::MenuItem, "Unfavourite 3 clips").is_some());
    harness.get_by_role_and_label(Role::MenuItem, "Add tag to 3 clips").click();
    harness.run();
    let field = harness.get_by_label("Add a tag to 3 clips");
    assert!(field.is_focused(), "the field has the keyboard");
    field.type_text("clutch");
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    settle(&mut harness);
    for id in 1..=6 {
        let tags = &support::shown(harness.state(), id).sidecar.tags;
        assert_eq!(tags.iter().any(|tag| tag == "clutch"), matches!(id, 1 | 3 | 4), "clip {id}");
    }
    assert!(harness.query_by_label("Add a tag to 3 clips").is_none(), "Enter closes it");
    harness.state_mut().take_edits();
    menu_on(&mut harness, 1);
    harness.get_by_role_and_label(Role::MenuItem, "Copy 3 files").click();
    harness.run();
    let videos = [1, 3, 4].map(|id| support::shown(harness.state(), id).video_path).to_vec();
    assert_eq!(harness.state_mut().take_edits(), [Action::CopyFiles(videos)]);
    menu_on(&mut harness, 1);
    harness.get_by_role_and_label(Role::MenuItem, "Delete 3 clips").click();
    harness.run();
    assert!(harness.query_by_label("Delete 3 clips?").is_some(), "one question for all");
}

/// A selection in one folder is shown there with every clip selected; the menu of a clip
/// outside the selection is the menu of that clip alone.
#[test]
fn show_in_folder_takes_a_selection_in_one_folder_and_an_outside_clip_stays_alone() {
    let (_scratch, mut harness) = library("select-reveal", HeldWrites::open());
    for id in [2, 5] {
        click(&mut harness, id, Modifiers::COMMAND);
    }
    menu_on(&mut harness, 5);
    harness.get_by_role_and_label(Role::MenuItem, "Show in folder").click();
    harness.run();
    let videos = [2, 5].map(|id| support::shown(harness.state(), id).video_path).to_vec();
    assert_eq!(harness.state_mut().take_edits(), [Action::RevealInFolder(videos)]);
    menu_on(&mut harness, 4);
    assert!(!rests(&harness, "Rename"), "a clip outside the selection renames");
    harness.get_by_role_and_label(Role::MenuItem, "Favourite").click();
    harness.run();
    settle(&mut harness);
    for id in 1..=6 {
        let is_favourite = support::shown(harness.state(), id).sidecar.favourite;
        assert_eq!(is_favourite, id == 4, "only the clip itself: {id}");
    }
}

/// The menu's Select starts a selection without Ctrl or the keyboard, and Deselect on a selected
/// clip drops it again.
#[test]
fn the_menus_select_starts_a_selection_and_deselect_ends_it() {
    let (_scratch, mut harness) = library("select-from-menu", HeldWrites::open());
    menu_on(&mut harness, 3);
    harness.get_by_role_and_label(Role::MenuItem, "Select").click();
    harness.run();
    assert_eq!(selected(&harness), [3], "the menu's clip is selected");
    assert!(harness.state_mut().take_edits().is_empty(), "and nothing opened");
    click(&mut harness, 5, Modifiers::NONE);
    assert_eq!(selected(&harness), [3, 5], "a plain click then adds to it");
    menu_on(&mut harness, 5);
    harness.get_by_role_and_label(Role::MenuItem, "Deselect").click();
    harness.run();
    assert_eq!(selected(&harness), [3], "Deselect drops the menu's clip alone");
}

/// The keys of a selected tile do what its menu does: F stars every selected clip, F2 rests.
#[test]
fn a_selected_tiles_keys_act_as_its_menu_does() {
    let (_scratch, mut harness) = library("select-menu-keys", HeldWrites::open());
    for id in [2, 3] {
        click(&mut harness, id, Modifiers::COMMAND);
    }
    harness.get_by_label_contains("Round 3,").focus();
    harness.run();
    harness.key_press(Key::F);
    harness.run();
    settle(&mut harness);
    for id in 1..=6 {
        let is_favourite = support::shown(harness.state(), id).sidecar.favourite;
        assert_eq!(is_favourite, matches!(id, 2 | 3), "clip {id}");
    }
    harness.key_press(Key::F2);
    harness.run();
    assert!(!harness.state().library.is_details_open(), "Rename is of one clip");
}
