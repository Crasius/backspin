//! Settings, Export: a walkthrough that changes a limit and sees the table and the saved file
//! follow, deletes a preset and takes it back with Undo, and drags a preset to another place;
//! More's rows; Empty's question; the search's way to the section. With `BSP_SHOTS` set it shoots
//! the section as `export-settings-<palette>` and `export-settings-more`, at the size the app gives
//! a settings page beside its sidebar.

use std::os::windows::fs::OpenOptionsExt;

use bsp_model::settings::{Limit, Settings, Theme};
use egui::accesskit::Role;
use egui::{Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::Settle as _;
use super::{Scratch, State, harness, press, saved, search, settle, show_page, shows};
use crate::Page;
use crate::page::Action;

/// The section beside the app's 228 px sidebar in a 1440 by 900 window, under the window's caption
/// strip.
const SIZE: egui::Vec2 = vec2(1212.0, 868.0);

fn export_harness(scratch: &Scratch) -> Harness<'static, State> {
    let mut harness = harness(scratch, Settings::default(), SIZE);
    harness.run_settled();
    show_page(&mut harness, Page::Export);
    settle_folder(&mut harness);
    harness
}

/// Lets the folder's read come in, so the head says what the folder holds.
fn settle_folder(harness: &mut Harness<'_, State>) {
    assert!(super::writes_end(harness), "the folder's read still runs");
    harness.run_settled();
}

/// The names of the presets' rows, top to bottom.
fn listed(harness: &Harness<'_, State>) -> Vec<String> {
    let mut rows: Vec<(f32, String)> = ["Discord", "YouTube", "Compact"]
        .into_iter()
        .filter_map(|name| {
            harness
                .query_by_role_and_label(Role::Button, name)
                .map(|node| (node.rect().top(), name.to_owned()))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, name)| name).collect()
}

fn center(harness: &Harness<'_, State>, name: &str) -> Pos2 {
    harness.get_by_role_and_label(Role::Button, name).rect().center()
}

fn drag(harness: &mut Harness<'_, State>, from: Pos2, to: Pos2) {
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(Pos2::new(from.x, f32::midpoint(from.y, to.y)));
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run_settled();
}

#[test]
fn a_limit_changes_the_table_and_the_file_a_delete_undoes_and_a_drag_reorders() {
    let scratch = Scratch::new("export-walk");
    let mut harness = export_harness(&scratch);
    assert_eq!(listed(&harness), ["Discord", "YouTube", "Compact"], "the shipped three in order");
    assert!(shows(&harness, "0:15: 1080p60 at 10.1 Mbit/s, 20 MB"), "Discord is chosen first");
    assert!(shows(&harness, "2:00: 480p30 at 1.1 Mbit/s, rough, 20 MB"));
    assert!(shows(&harness, "No exports in the folder yet."));

    // Fits in 20 MB, one step up.
    press(&mut harness, Role::Button, "Higher Fits in");
    harness.run_settled();
    assert!(shows(&harness, "2:00: 720p30 at 1.5 Mbit/s, 25 MB"), "the table follows at once");
    settle(&mut harness);
    assert_eq!(saved(&scratch).export.presets[0].limit, Limit::megabytes(25), "saved at once");
    let reset = harness.get_by_role_and_label(Role::Button, "Reset Discord");
    assert!(!reset.accesskit_node().is_disabled(), "a changed shipped preset offers Reset");

    // Delete removes at once; Undo puts it back in its place.
    press(&mut harness, Role::Button, "Delete Discord");
    harness.run_settled();
    assert_eq!(listed(&harness), ["YouTube", "Compact"]);
    assert!(shows(&harness, "\u{201c}Discord\u{201d} deleted."));
    settle(&mut harness);
    assert_eq!(saved(&scratch).export.presets.len(), 2, "the delete is saved");
    assert!(shows(&harness, "0:15: 1440p60 at 24.0 Mbit/s, 45 MB"), "YouTube is chosen now");
    press(&mut harness, Role::Button, "Undo");
    harness.run_settled();
    assert_eq!(listed(&harness), ["Discord", "YouTube", "Compact"]);
    settle(&mut harness);
    let back = saved(&scratch).export.presets;
    assert_eq!(
        (back[0].name.as_str(), back[0].limit),
        ("Discord", Limit::megabytes(25)),
        "as it was"
    );

    // Discord dragged below Compact.
    let (from, below) = (center(&harness, "Discord"), center(&harness, "Compact"));
    drag(&mut harness, from, Pos2::new(from.x, below.y + 20.0));
    assert_eq!(listed(&harness), ["YouTube", "Compact", "Discord"]);
    settle(&mut harness);
    let order: Vec<String> = saved(&scratch).export.presets.into_iter().map(|p| p.name).collect();
    assert_eq!(order, ["YouTube", "Compact", "Discord"], "the menu takes the new order");

    // The drag's keyboard way: Alt+Up on the focused row.
    harness.get_by_role_and_label(Role::Button, "Discord").focus();
    harness.run_settled();
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowUp);
    harness.run_settled();
    assert_eq!(listed(&harness), ["YouTube", "Discord", "Compact"]);
    shoot(&mut harness, "export-settings-after-walk");
}

#[test]
fn more_unfolds_the_four_rows_and_new_preset_adds_a_chosen_copy_of_compact() {
    let scratch = Scratch::new("export-more");
    let mut harness = export_harness(&scratch);
    assert!(shows(&harness, "H.264, one mixed sound track at 128 kbit/s, overlay burnt in"));
    assert!(harness.query_by_role_and_label(Role::ComboBox, "Codec").is_none(), "folded");
    press(&mut harness, Role::Button, "More");
    harness.run_settled();
    for (role, name) in [(Role::ComboBox, "Codec"), (Role::ComboBox, "Sound quality")] {
        assert!(harness.query_by_role_and_label(role, name).is_some(), "{name}");
    }
    press(&mut harness, Role::RadioButton, "Separate tracks");
    harness.run_settled();
    assert!(shows(&harness, "Only for one mixed track."), "Sound quality says why it rests");
    shoot(&mut harness, "export-settings-more");

    press(&mut harness, Role::Button, "New preset");
    harness.run_settled();
    let named = harness.query_all_by_role_and_label(Role::Button, "New preset").count();
    assert_eq!(named, 2, "the new row beside the foot's button");
    assert!(shows(&harness, "8 Mbit/s, up to 1080p60, H.264"), "a copy of Compact");
    settle(&mut harness);
    let presets = saved(&scratch).export.presets;
    assert_eq!(presets.last().map(|p| p.name.as_str()), Some("New preset"));
    let field = harness.get_by_role_and_label(Role::TextInput, "Name");
    assert_eq!(field.value().as_deref(), Some("New preset"), "the new one is chosen");
}

#[test]
fn empty_asks_first_and_deletes_only_the_exports_for_good() {
    let scratch = Scratch::new("export-empty");
    let exports = scratch.paths().clips_dir().join("Exports");
    std::fs::create_dir_all(&exports).unwrap();
    std::fs::write(exports.join("a - Discord.mp4"), vec![0u8; 2_000_000]).unwrap();
    let open = exports.join("held - YouTube.mp4");
    std::fs::write(&open, vec![0u8; 1_000_000]).unwrap();
    std::fs::write(exports.join("notes.txt"), b"mine").unwrap();
    let mut harness = export_harness(&scratch);
    assert!(shows(&harness, "2 files, 3.0 MB in the folder."));
    press(&mut harness, Role::Button, "Empty the Exports folder");
    harness.run_settled();
    assert!(
        shows(&harness, "Deletes the 2 exports (3.0 MB)"),
        "the question names what goes, and where"
    );
    assert!(
        shows(&harness, "permanently. This can't be undone. Your clips stay."),
        "and that nothing brings them back"
    );
    assert!(!shows(&harness, "Recycle Bin"));
    harness.get_by_role_and_label(Role::Button, "Cancel").click();
    harness.run_settled();
    assert!(exports.join("a - Discord.mp4").exists(), "Cancel keeps it");
    // An upload dialog that holds an export open without sharing its delete.
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&open).unwrap();
    press(&mut harness, Role::Button, "Empty the Exports folder");
    harness.run_settled();
    harness.get_by_role_and_label(Role::Button, "Empty folder").click();
    harness.run_settled();
    settle_folder(&mut harness);
    assert!(!exports.join("a - Discord.mp4").exists(), "deleted for good");
    assert!(exports.join("notes.txt").exists(), "only exports go");
    assert!(open.exists(), "the held one stays");
    assert!(shows(&harness, "1 file, 1.0 MB in the folder."));
    assert!(shows(
        &harness,
        "1 export stayed: open in another program, or Windows could not delete it."
    ));
    drop(held);
}

#[test]
fn the_search_finds_the_section_and_opens_it() {
    let scratch = Scratch::new("export-search");
    let mut harness = harness(&scratch, Settings::default(), SIZE);
    harness.run_settled();
    assert_eq!(harness.state().page().finds("compact"), [Page::Export]);
    assert_eq!(harness.state().page().finds("exports folder"), [Page::Export]);
    search(&mut harness, "presets");
    press(&mut harness, Role::Button, "Open Export for Export presets");
    harness.run_settled();
    assert_eq!(harness.state().actions.last(), Some(&Action::Open(Page::Export)));
}

#[test]
fn open_export_chooses_the_preset_it_names() {
    let scratch = Scratch::new("export-open");
    let mut harness = export_harness(&scratch);
    let youtube = bsp_model::settings::PresetId::new("youtube");
    let page = crate::open_export(harness.state_mut().page_mut(), Some(&youtube));
    assert_eq!(page, Page::Export);
    harness.run_settled();
    let field = harness.get_by_role_and_label(Role::TextInput, "Name");
    assert_eq!(field.value().as_deref(), Some("YouTube"));
}

/// Regression: the folder's read is taken in on every page (`SettingsPage::poll`). Taken in only
/// while Export showed, a read that ended after the page left kept the page loading for good,
/// and the audits' `pictures_loaded` failed whenever a re-read started just before they moved on.
/// The read starts here while General shows, as one Export started on its last frame would end.
#[test]
fn a_read_that_ends_after_export_left_stops_the_loading() {
    let scratch = Scratch::new("export-leave");
    let mut harness = harness(&scratch, Settings::default(), SIZE);
    show_page(&mut harness, Page::General);
    harness.run_settled();
    let (ctx, folder) = (harness.ctx.clone(), scratch.root().to_path_buf());
    harness.state_mut().page_mut().view.export.folder.want(&ctx, &folder, 0.0);
    assert!(harness.state().page().is_loading(), "the folder's read runs");
    settle_folder(&mut harness);
    assert!(!harness.state().page().is_loading(), "the read was taken in on General");
}

#[test]
fn the_section_shoots_as_the_board_in_both_palettes() {
    let scratch = Scratch::new("export-shots");
    let mut harness = export_harness(&scratch);
    for (theme, palette) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        ui_theme::theme::activate(&harness.ctx, theme);
        harness.run_settled();
        shoot(&mut harness, &format!("export-settings-{palette}"));
    }
}

/// Writes the shot `name` when `BSP_SHOTS` names a folder.
fn shoot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    ui_theme::test_support::shots::save(harness, name).unwrap();
}
