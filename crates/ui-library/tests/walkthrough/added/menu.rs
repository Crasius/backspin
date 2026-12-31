//! What add-ons put into a clip's menu, a heading's menu and the bar of a selection: where each
//! entry stands, how it is named, what it runs on, and its key.

use backspin_contract::clip::ClipId as Id;
use backspin_contract::group::{Group, Known, Step};
use backspin_contract::link::About;
use backspin_contract::place::{Content, Contribution, Does, Place, SelectionButton};
use backspin_contract::view::{MenuEntry, Value};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::logic::filter::Filter;

use super::{Added, BOARD, LEAGUE, VALORANT, host, only, stage, stage_of, with_own};
use crate::host::{Done, Host, adds};
use crate::support::{self, App, card_rect, settle};

/// A group of Backspin's.
pub(super) fn known(known: Known) -> Group {
    Group(vec![Step { key: known.key().to_owned(), ..Step::default() }])
}

/// An entry of a menu that belongs to `group`.
fn of(group: Known, id: &str, place: Place, title: &str) -> Contribution {
    Contribution { group: Some(known(group)), ..adds(id, place, title, None) }
}

/// Add-ons that say what their entries belong to; the match of clip 2 has two.
fn sorted() -> Added {
    let (host, _) = host();
    let menu = |group, id, title| of(group, id, Place::ClipMenu, title);
    let pick = menu(Known::Organise, "pick", "Add to collection");
    let clean = menu(Known::Make, "clean", "Clean the microphone");
    let of_match = Contribution {
        does: Does::Asks,
        game: Some(LEAGUE.to_owned()),
        ..menu(Known::About, "match", "Match")
    };
    let entry = |label: &str| MenuEntry { label: label.to_owned(), ..MenuEntry::default() };
    let small = MenuEntry { action: Some(5), ..entry("Small") };
    let link = MenuEntry { entries: vec![small], ..entry("Share link") };
    for clip in [1, 2] {
        host.show("cloud", "link", About::Clips(vec![Id(clip)]), Content::Menu(vec![link.clone()]));
    }
    let addons = vec![
        ("discord", vec![menu(Known::Share, "send", "Send to Discord")]),
        ("odd", vec![adds("odd", Place::ClipMenu, "Something else", None)]),
        (
            "highlights",
            vec![
                menu(Known::Make, "video", "Make a video"),
                of(Known::Make, "group-video", Place::GroupMenu, "Make a video"),
            ],
        ),
        ("best", vec![of(Known::Make, "best", Place::GroupMenu, "Make the best play")]),
        ("microphone", vec![Contribution { key: Some("Ctrl+M".to_owned()), ..clean }]),
        (
            "organise",
            vec![
                Contribution { key: Some("C".to_owned()), ..pick },
                menu(Known::Organise, "tags", "Tags"),
            ],
        ),
        ("cloud", vec![Contribution { does: Does::Asks, ..menu(Known::Share, "link", "Links") }]),
        ("league", vec![of_match, adds("wall", Place::Wall, "By match", Some(LEAGUE))]),
    ];
    (host, addons)
}

pub(super) fn items(harness: &Harness<'_, App>) -> Vec<String> {
    let items = harness.query_all_by_role(Role::MenuItem);
    items.filter_map(|item| item.accesskit_node().label()).collect()
}

pub(super) fn open_menu(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label_contains(label).click_secondary();
    harness.run();
    harness.run();
}

/// Marks clips 1 and 2.
pub(super) fn choose_two(harness: &mut Harness<'_, App>) {
    for id in [1, 2] {
        harness.remove_cursor();
        harness.run();
        harness.get_by_label_contains(&format!("Round {id},")).click_modifiers(Modifiers::COMMAND);
        harness.run();
    }
}

pub(super) fn ran(id: &str, clips: &[u128]) -> Done {
    Done::Ran {
        contribution: id.to_owned(),
        about: About::Clips(clips.iter().map(|&clip| Id(clip)).collect()),
    }
}

pub(super) fn acted(id: &str, clip: u128, action: u32) -> Done {
    let about = About::Clips(vec![Id(clip)]);
    Done::Acted { contribution: id.to_owned(), about, action, value: Value::None }
}

#[test]
fn the_clip_menu_holds_the_add_ons_entries_for_one_clip_and_for_a_selection() {
    let (mut harness, host, _scratch) = stage(Theme::Dark, BOARD);
    support::choose(&mut harness, 2, "Send to Discord");
    assert_eq!(host.take_done(), [ran("send", &[2])]);
    support::choose(&mut harness, 2, "Copy match id");
    assert_eq!(host.take_done(), [acted("match", 2, 2)]);
    // A selection over two games keeps what fits both, and the key acts on all of it.
    choose_two(&mut harness);
    harness.get_by_label_contains("Round 1,").click_secondary();
    harness.run();
    assert!(harness.query_by_role_and_label(Role::MenuItem, "Send to Discord").is_some());
    assert!(harness.query_by_role_and_label(Role::MenuItem, "Match").is_none(), "League's alone");
    harness.key_press(Key::Escape);
    harness.run();
    harness.get_by_label_contains("Round 1,").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::D);
    harness.run();
    assert_eq!(host.take_done(), [ran("send", &[1, 2])]);
}

#[test]
fn each_entry_stands_at_its_groups_place_and_those_of_several_add_ons_fold() {
    let (mut harness, host, _scratch) = stage_of(sorted(), Filter::default(), Theme::Dark, BOARD);
    let first = ["Play", "Share", "Select", "Edit details", "Rename", "Add to collection", "Tags"];
    let own = ["Favourite", "Trim", "Show in folder", "Copy file", "Export"];
    let last = ["Make", "Open match page", "Copy match id", "Something else", "Delete"];
    open_menu(&mut harness, "Round 2,");
    assert_eq!(items(&harness), [&first[..], &own, &last].concat());
    harness.get_by_role_and_label(Role::MenuItem, "Share").hover();
    harness.run();
    for said in ["Send to Discord", "Share link"] {
        assert!(harness.query_by_label(said).is_some(), "{said} beside Share");
    }
    harness.get_by_role_and_label(Role::MenuItem, "Share link").hover();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Small").click();
    harness.run();
    assert_eq!(host.take_done(), [acted("link", 2, 5)]);
    // Off again: the app's own menu as it is without add-ons, nothing empty in it.
    host.set(&[]);
    harness.remove_cursor();
    harness.run();
    settle(&mut harness);
    open_menu(&mut harness, "Round 2,");
    let first = ["Play", "Select", "Edit details", "Rename"];
    assert_eq!(items(&harness), [&first[..], &own, &["Delete"]].concat());
}

#[test]
fn a_key_works_for_an_entry_that_is_folded_away() {
    let (mut harness, host, _scratch) = stage_of(sorted(), Filter::default(), Theme::Dark, BOARD);
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::M);
    harness.run();
    assert_eq!(host.take_done(), [ran("clean", &[2])]);
    harness.key_press(Key::C);
    harness.run();
    assert_eq!(host.take_done(), [ran("pick", &[2])]);
    // X opens Export's presets, however many entries stand above it.
    harness.key_press(Key::X);
    harness.run();
    assert!(harness.query_by_role_and_label(Role::MenuItem, "Edit presets\u{2026}").is_some());
}

/// Regression: Ctrl+C and Ctrl+F are taken with Shift held too, so an entry with the longer key never
/// ran.
#[test]
fn a_longer_key_of_an_entry_goes_before_backspins_own_and_one_nobody_has_stays_its_own() {
    let (host, mut addons) = sorted();
    let entry = |id, title, key: &str| Contribution {
        key: Some(key.to_owned()),
        ..of(Known::Organise, id, Place::ClipMenu, title)
    };
    let own = [entry("code", "Copy code", "Ctrl+Shift+C"), entry("find", "Find", "Ctrl+Shift+F")];
    addons.push(("codes", own.to_vec()));
    let (mut harness, host, _scratch) =
        stage_of((host, addons), Filter::default(), Theme::Dark, BOARD);
    harness.get_by_label_contains("Round 2,").focus();
    harness.run();
    let both = Modifiers::COMMAND | Modifiers::SHIFT;
    for (key, id) in [(Key::C, "code"), (Key::F, "find")] {
        harness.key_press_modifiers(both, key);
        harness.run();
        assert_eq!(host.take_done(), [ran(id, &[2])]);
    }
    assert!(harness.state_mut().take_edits().is_empty(), "no file was copied");
    harness.key_press_modifiers(both, Key::A);
    harness.run();
    let clips = support::ids(harness.state()).len();
    let bar = format!("{clips} clips selected");
    assert!(harness.query_by_role_and_label(Role::Heading, &bar).is_some(), "as Ctrl+A: {bar}");
}

/// An add-on that sorts clips and one that shares them: words for several, a button for the
/// selection, an entry that runs by itself and has its other ways beside it.
fn sorts() -> Added {
    let entry = |id: &str, title: &str, of_many: &str, key: &str| Contribution {
        title_of_many: of_many.to_owned(),
        key: Some(key.to_owned()),
        changes_clip: true,
        ..of(Known::Organise, id, Place::ClipMenu, title)
    };
    let button = SelectionButton {
        label: "Collect".to_owned(),
        hint: "Collect them (C)".to_owned(),
        name_of_one: "Collect the 1 clip selected".to_owned(),
        name_of_many: "Collect the {count} clips selected".to_owned(),
    };
    let collect = Contribution {
        in_selection_bar: Some(button),
        ..entry("collect", "Collect", "Collect {count} clips", "C")
    };
    let link = Contribution {
        does: Does::Asks,
        one_clip: true,
        ..of(Known::Share, "link", Place::ClipMenu, "Share link")
    };
    let way = |label: &str, detail: &str, action: u32| MenuEntry {
        label: label.to_owned(),
        detail: detail.to_owned(),
        action: Some(action),
        ..MenuEntry::default()
    };
    let best = MenuEntry { is_checked: true, ..way("Original", "1080p60", 1) };
    let share = MenuEntry {
        entries: vec![best, way("Small", "720p60", 2)],
        note: "Clips over 10 minutes are cut".to_owned(),
        ..way("Share link", "", 9)
    };
    let host = Host::default();
    host.show("cloud", "link", About::Clips(vec![Id(2)]), Content::Menu(vec![share]));
    let sorts = vec![entry("tag", "Tag", "Tag {count} clips", "T"), collect];
    (host, vec![("organise", sorts), ("cloud", vec![link])])
}

#[test]
fn on_a_selection_an_entry_says_how_many_and_has_its_button_and_its_key() {
    let (mut harness, host, _scratch) = stage_of(sorts(), Filter::default(), Theme::Dark, BOARD);
    choose_two(&mut harness);
    open_menu(&mut harness, "Round 2,");
    let said = items(&harness);
    assert_eq!(said[..2], ["Play", "Share link"], "for the clip whose menu it is");
    assert_eq!(said[5..7], ["Tag 2 clips", "Collect 2 clips"]);
    harness.get_by_role_and_label(Role::MenuItem, "Tag 2 clips").click();
    harness.run();
    assert_eq!(host.take_done(), [ran("tag", &[1, 2])]);
    let picked = |harness: &Harness<'_, App>| harness.state().added.as_ref().unwrap().1.picked();
    let at = picked(&harness).expect("it says where it was picked");
    assert_eq!(at.rect, card_rect(&harness, 2), "at the clip whose menu it was");
    assert!(at.from.is_some(), "which gets the keyboard back");

    let button = harness.get_by_role_and_label(Role::Button, "Collect the 2 clips selected");
    let rect = button.rect();
    button.click();
    harness.run();
    assert_eq!(host.take_done(), [ran("collect", &[1, 2])]);
    assert_eq!(picked(&harness).unwrap().rect, rect);

    // Without a clip under the keyboard only the one with a button takes the selection.
    harness.key_press(Key::T);
    harness.run();
    harness.key_press(Key::C);
    harness.run();
    assert_eq!(host.take_done(), [ran("collect", &[1, 2])]);
}

#[test]
fn an_entry_with_other_ways_beside_it_runs_by_itself() {
    let (mut harness, host, _scratch) = stage_of(sorts(), Filter::default(), Theme::Dark, BOARD);
    open_menu(&mut harness, "Round 2,");
    harness.get_by_role_and_label(Role::MenuItem, "Share link").hover();
    harness.run();
    for said in ["Original", "Small"] {
        let way = harness.query_by_role_and_label(Role::MenuItemCheckBox, said);
        assert!(way.is_some(), "{said}");
    }
    harness.get_by_role_and_label(Role::MenuItem, "Share link").click();
    harness.run();
    assert_eq!(host.take_done(), [acted("link", 2, 9)]);
}

#[test]
fn an_add_on_is_asked_as_the_button_goes_down_so_the_menu_opens_whole() {
    let (mut harness, host, _scratch) = stage_of(sorts(), Filter::default(), Theme::Dark, BOARD);
    let pos = card_rect(&harness, 2).center();
    harness.event(egui::Event::PointerMoved(pos));
    harness.step();
    let about = About::Clips(vec![Id(2)]);
    assert!(!host.is_asked("link", &about), "not while the pointer only passes");
    let (button, modifiers) = (egui::PointerButton::Secondary, Modifiers::NONE);
    harness.event(egui::Event::PointerButton { pos, button, pressed: true, modifiers });
    harness.step();
    assert!(host.is_asked("link", &about));
    assert!(items(&harness).is_empty(), "the menu opens as the button comes up");
}

#[test]
fn an_entry_whose_add_on_has_not_answered_rests() {
    let (mut harness, host, _scratch) = stage_of(sorts(), Filter::default(), Theme::Dark, BOARD);
    open_menu(&mut harness, "Round 4,");
    let rests = |harness: &Harness<'_, App>| {
        let share = harness.get_by_role_and_label(Role::MenuItem, "Share link");
        share.accesskit_node().is_disabled()
    };
    assert!(rests(&harness), "it stands there while it is asked");
    let link =
        MenuEntry { action: Some(1), label: "Share link".to_owned(), ..MenuEntry::default() };
    host.show("cloud", "link", About::Clips(vec![Id(4)]), Content::Menu(vec![link]));
    harness.run();
    assert!(!rests(&harness));
}

#[test]
fn a_headings_menu_folds_what_is_alike_unless_there_is_nothing_else() {
    let (mut harness, host, _scratch) = stage_of(sorted(), Filter::default(), Theme::Dark, BOARD);
    open_menu(&mut harness, "Ahri, Ranked");
    assert_eq!(items(&harness), ["Copy build", "Make"]);
    harness.get_by_role_and_label(Role::MenuItem, "Make").hover();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Make the best play").click();
    harness.run();
    assert_eq!(host.take_done(), [ran("best", &[2, 3, 4])]);
    open_menu(&mut harness, "Yesterday");
    assert_eq!(items(&harness), ["Make a video", "Make the best play"], "no line to open first");
}

/// A heading its add-on draws itself has the menu every other heading has.
#[test]
fn a_heading_an_add_on_drew_itself_keeps_the_menu_of_its_group() {
    let (host, mut addons) = host();
    let make = |id, title| of(Known::Make, id, Place::GroupMenu, title);
    let own = vec![make("group-video", "Make a video"), make("best", "Make the best play")];
    addons.push(("highlights", own));
    let added = with_own((host, addons));
    let (mut harness, host, _scratch) = stage_of(added, only(VALORANT), Theme::Dark, BOARD);
    open_menu(&mut harness, "Ascent");
    assert_eq!(items(&harness), ["Make a video", "Make the best play"]);
    harness.get_by_role_and_label(Role::MenuItem, "Make a video").click();
    harness.run();
    assert_eq!(host.take_done(), [ran("group-video", &[7, 8, 9, 10, 11, 12, 13, 14])]);
}
