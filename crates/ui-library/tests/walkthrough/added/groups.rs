//! What several add-ons have together, in the menus, the bar of a selection and over the wall. None
//! of them knows of another: each only names the group.

use backspin_contract::clip::ClipId as Id;
use backspin_contract::group::{Group, Known, Step};
use backspin_contract::link::About;
use backspin_contract::place::{Content, Contribution, Does, Place, SelectionButton};
use backspin_contract::view::{Icon, MenuEntry};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::logic::filter::Filter;

use super::menu::{acted, choose_two, items, known, open_menu, ran};
use super::{Added, BOARD, stage_of};
use crate::host::{Host, adds};
use crate::support::{App, settle};

fn below(mut group: Group, key: &str, word: &str) -> Group {
    group.0.push(Step { key: key.to_owned(), word: word.to_owned(), ..Step::default() });
    group
}

/// An upload of the storage `name`.
fn upload(name: &str) -> Contribution {
    Contribution {
        group: Some(known(Known::Uploads)),
        alone: format!("Upload to {name}"),
        title_of_many: format!("Upload {{count}} clips to {name}"),
        ..adds(name, Place::ClipMenu, name, None)
    }
}

/// Three storages, the last of which decides per clip and has two ways.
fn three() -> Added {
    let asks = Contribution { does: Does::Asks, ..upload("Cloud") };
    let nas = Contribution { key: Some("Ctrl+U".to_owned()), ..upload("NAS") };
    let own = vec![("nas", vec![nas]), ("s3", vec![upload("S3")]), ("cloud", vec![asks])];
    (Host::default(), own)
}

fn ways() -> Content {
    let entry = |label: &str, action: u32| MenuEntry {
        label: label.to_owned(),
        action: Some(action),
        ..MenuEntry::default()
    };
    Content::Menu(vec![entry("Cloud now", 1), entry("Cloud tonight", 2)])
}

fn started(added: Added) -> (Harness<'static, App>, Host, crate::support::Scratch) {
    stage_of(added, Filter::default(), Theme::Dark, BOARD)
}

fn point_at(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_role_and_label(Role::MenuItem, label).hover();
    harness.run();
}

fn rect_of(harness: &Harness<'_, App>, label: &str) -> Rect {
    harness.get_by_role_and_label(Role::MenuItem, label).rect()
}

fn rests(harness: &Harness<'_, App>, label: &str) -> bool {
    harness.get_by_role_and_label(Role::MenuItem, label).accesskit_node().is_disabled()
}

fn has(harness: &Harness<'_, App>, label: &str) -> bool {
    harness.query_by_role_and_label(Role::MenuItem, label).is_some()
}

/// The add-ons that are on now.
fn turn(harness: &mut Harness<'_, App>, host: &Host, on: &[(&str, Vec<Contribution>)]) {
    host.set(on);
    harness.run();
}

#[test]
fn three_add_ons_that_do_not_know_each_other_share_one_line() {
    let (host, addons) = three();
    host.show("cloud", "Cloud", About::Clips(vec![Id(2)]), ways());
    let (mut harness, host, _scratch) = started((host, addons.clone()));
    open_menu(&mut harness, "Round 2,");
    let shown = items(&harness);
    assert_eq!(shown.iter().filter(|own| *own == "Uploads").count(), 1, "{shown:?}");
    point_at(&mut harness, "Uploads");
    for own in ["NAS", "S3", "Cloud now", "Cloud tonight"] {
        assert!(has(&harness, own), "{own}");
    }
    harness.get_by_role_and_label(Role::MenuItem, "Cloud tonight").click();
    harness.run();
    assert_eq!(host.take_done(), [acted("Cloud", 2, 2)]);

    // It goes with the others: one alone says all of it itself, for every clip.
    turn(&mut harness, &host, &addons[..1]);
    open_menu(&mut harness, "Round 2,");
    let shown = items(&harness);
    assert!(shown.contains(&"Upload to NAS".to_owned()), "{shown:?}");
    assert!(!shown.contains(&"Uploads".to_owned()), "{shown:?}");
}

/// Whoever is on and in the group counts, whatever it has to say about this clip.
#[test]
fn the_menu_is_built_the_same_for_a_clip_one_of_them_has_nothing_for() {
    let (host, mut addons) = three();
    addons.remove(1);
    host.show("cloud", "Cloud", About::Clips(vec![Id(2)]), Content::Nothing);
    let (mut harness, _host, _scratch) = started((host, addons));
    open_menu(&mut harness, "Round 2,");
    point_at(&mut harness, "Uploads");
    assert!(has(&harness, "NAS") && !has(&harness, "Upload to NAS"));
}

#[test]
fn an_open_menu_stays_as_it_is_while_the_add_ons_in_it_change() {
    let (mut harness, host, _scratch) = started(three());
    let (_, addons) = three();
    open_menu(&mut harness, "Round 2,");
    point_at(&mut harness, "Uploads");
    let rows = ["NAS", "S3", "Cloud", "Uploads", "Delete"];
    let before = rows.map(|own| rect_of(&harness, own));
    assert!(rests(&harness, "Cloud"), "it has not answered");

    // Slow: what arrives opens beside its line.
    host.show("cloud", "Cloud", About::Clips(vec![Id(2)]), ways());
    harness.run();
    assert_eq!(rows.map(|own| rect_of(&harness, own)), before);
    assert!(!rests(&harness, "Cloud"));
    point_at(&mut harness, "Cloud");
    assert!(has(&harness, "Cloud tonight"));

    // Off, and hidden by the user.
    turn(&mut harness, &host, &[addons[1].clone(), addons[2].clone()]);
    harness.state().added.as_ref().unwrap().1.set_hidden(vec!["s3/S3".to_owned()]);
    harness.run();
    assert_eq!(rows.map(|own| rect_of(&harness, own)), before);
    harness.get_by_role_and_label(Role::MenuItem, "NAS").click();
    harness.run();
    assert_eq!(host.take_done(), [], "it is gone, so nothing runs");
    let failed = harness.state().added.as_ref().unwrap().1.take_failed();
    assert_eq!(failed.len(), 1, "and the user hears so: {failed:?}");
    assert_eq!(failed[0].0, "nas");

    // The next one is merged anew.
    open_menu(&mut harness, "Round 2,");
    let shown = items(&harness);
    assert!(shown.contains(&"Uploads".to_owned()) || shown.contains(&"Cloud".to_owned()));
    assert!(!shown.contains(&"NAS".to_owned()), "{shown:?}");
}

#[test]
fn a_grouped_entry_says_how_many_only_where_no_word_stands_over_it() {
    let (host, addons) = three();
    let (mut harness, host, _scratch) = started((host, addons[..2].to_vec()));
    choose_two(&mut harness);
    open_menu(&mut harness, "Round 2,");
    point_at(&mut harness, "Uploads");
    harness.get_by_role_and_label(Role::MenuItem, "S3").click();
    harness.run();
    assert_eq!(host.take_done(), [ran("S3", &[1, 2])]);
    turn(&mut harness, &host, &addons[..1]);
    open_menu(&mut harness, "Round 2,");
    assert!(has(&harness, "Upload 2 clips to NAS"), "{:?}", items(&harness));
}

#[test]
fn the_key_of_a_grouped_entry_works_with_the_menu_closed() {
    let (mut harness, host, _scratch) = started(three());
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::U);
    harness.run();
    assert_eq!(host.take_done(), [ran("NAS", &[2])]);
}

#[test]
fn a_group_in_a_group_opens_beside_it() {
    let backups = below(known(Known::Uploads), "backups", "Backups");
    let daily =
        MenuEntry { label: "Every day".to_owned(), action: Some(4), ..MenuEntry::default() };
    let holds = MenuEntry { group: Some(backups), entries: vec![daily], ..MenuEntry::default() };
    let host = Host::default();
    host.show("plans", "plans", About::Clips(vec![Id(2)]), Content::Menu(vec![holds]));
    let plans =
        Contribution { does: Does::Asks, ..adds("plans", Place::ClipMenu, "Backups", None) };
    let addons = vec![("nas", vec![upload("NAS")]), ("plans", vec![plans])];
    let (mut harness, host, _scratch) = started((host, addons));
    open_menu(&mut harness, "Round 2,");
    point_at(&mut harness, "Uploads");
    point_at(&mut harness, "Backups");
    harness.get_by_role_and_label(Role::MenuItem, "Every day").click();
    harness.run();
    assert_eq!(host.take_done(), [acted("plans", 2, 4)]);
}

/// Where an export can go stands under Export, beside the app's presets.
#[test]
fn ways_for_an_export_stand_under_export() {
    let send = Contribution {
        group: Some(known(Known::Export)),
        alone: "Export to the editor".to_owned(),
        ..adds("editor", Place::ClipMenu, "The editor", None)
    };
    let (mut harness, host, _scratch) = started((Host::default(), vec![("editor", vec![send])]));
    open_menu(&mut harness, "Round 2,");
    assert!(!has(&harness, "Export to the editor"));
    point_at(&mut harness, "Export");
    let (own, edit) = (rect_of(&harness, "The editor"), rect_of(&harness, "Edit presets\u{2026}"));
    assert!(own.bottom() <= edit.top());
    harness.get_by_role_and_label(Role::MenuItem, "The editor").click();
    harness.run();
    assert_eq!(host.take_done(), [ran("editor", &[2])]);
}

/// A tool above the wall, in a group with a word and an icon.
fn tool(id: &str, title: &str) -> Contribution {
    let mut group = below(Group::default(), "tables", "Tables");
    group.0[0].icon = Some(Icon::STACK);
    let alone = format!("Export as {title}");
    Contribution { group: Some(group), alone, ..adds(id, Place::WallTool, title, None) }
}

#[test]
fn tools_of_several_add_ons_are_one_button_and_one_alone_is_its_own() {
    let addons = vec![("csv", vec![tool("csv", "CSV")]), ("json", vec![tool("json", "JSON")])];
    let (mut harness, host, _scratch) = started((Host::default(), addons.clone()));
    harness.get_by_role_and_label(Role::Button, "Tables").click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "JSON").click();
    harness.run();
    let done = host.take_done();
    assert_eq!(done.len(), 1, "{done:?}");
    assert!(host.wall().is_some_and(|wall| !wall.clips.is_empty()), "it gets what the wall shows");
    turn(&mut harness, &host, &addons[..1]);
    settle(&mut harness);
    assert!(harness.query_by_role_and_label(Role::Button, "Export as CSV").is_some());
}

#[test]
fn buttons_for_a_selection_that_say_one_group_are_one_button() {
    let button = |name: &str| {
        let on_selection = Some(SelectionButton {
            label: format!("Upload to {name}"),
            ..SelectionButton::default()
        });
        Contribution { on_selection, ..upload(name) }
    };
    let addons = vec![("nas", vec![button("NAS")]), ("s3", vec![button("S3")])];
    let (mut harness, host, _scratch) = started((Host::default(), addons.clone()));
    choose_two(&mut harness);
    harness.get_by_role_and_label(Role::Button, "Uploads").click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "S3").click();
    harness.run();
    assert_eq!(host.take_done(), [ran("S3", &[1, 2])]);
    turn(&mut harness, &host, &addons[..1]);
    settle(&mut harness);
    assert!(harness.query_by_role_and_label(Role::Button, "Upload to NAS").is_some());
}
