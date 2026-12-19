//! The states without cards and their ways on (UW-01), the card of a clip that cannot play, and
//! the layout checks: cut text carries its full wording on hover, nothing overlaps or leaves the
//! window, at every window of the clip audit (UT-02).

use bsp_model::clip::ClipKind;
use bsp_model::settings::HotkeyAction;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, Node};
use ui_library::{Action, SettingsSection};
use ui_theme::test_support::{clip_audit, clip_check};

use crate::support::{self, App, Clip, HeldWrites, Scratch, WINDOW, cards, drawn, settle};

/// The button `label` lowest on the page: a state's way on, below the head's controls.
fn way<'h>(harness: &'h Harness<'_, App>, label: &'h str) -> Node<'h> {
    harness
        .get_all_by_role_and_label(Role::Button, label)
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap()
}

/// Types `text` into the head's search.
fn search(harness: &mut Harness<'_, App>, text: &str) {
    harness.get_by_role(Role::TextInput).focus();
    harness.run();
    harness.get_by_role(Role::TextInput).type_text(text);
    settle(harness);
}

/// Turns Favourites on in the filter and closes it.
fn only_favourites(harness: &mut Harness<'_, App>) {
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItemCheckBox, "Favourites").click();
    harness.run();
    harness.key_press(Key::Escape);
    settle(harness);
}

/// A primary click at `at`, where no node's centre is.
pub fn click_at(harness: &mut Harness<'_, App>, at: Pos2) {
    harness.hover_at(at);
    for pressed in [true, false] {
        let button = PointerButton::Primary;
        harness.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
}

#[test]
fn an_empty_library_names_the_hotkey_the_length_and_the_folder_and_changes_the_folder() {
    let scratch = Scratch::new("empty");
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    assert!(harness.query_by_label("No clips yet").is_some());
    let folder = scratch.paths().clips_dir().to_path_buf();
    let detail =
        format!("While a game runs, F8 saves the last 2:00. New clips go to {}.", folder.display());
    assert!(harness.query_by_label(&detail).is_some(), "the hotkey, the length and the folder");
    for control in [
        harness.get_by_role(Role::TextInput),
        harness.get_by_role_and_label(Role::Button, "Filter"),
    ] {
        assert!(control.accesskit_node().is_disabled(), "nothing to narrow yet");
    }
    harness.get_by_role_and_label(Role::Button, "Change folder").click();
    harness.run();
    assert_eq!(
        harness.state_mut().take_edits(),
        [Action::OpenSettings(SettingsSection::ClipFolder)]
    );
}

#[test]
fn an_empty_library_without_a_save_hotkey_leads_to_one_first() {
    let scratch = Scratch::new("empty-unbound");
    let mut app = App::new(&scratch, HeldWrites::open());
    app.hotkeys.bindings.insert(HotkeyAction::SaveClip, None);
    let mut harness = support::harness(app, WINDOW);
    settle(&mut harness);
    let folder = scratch.paths().clips_dir().display().to_string();
    let detail = format!("Set a hotkey to save the last 2:00 of a game. New clips go to {folder}.");
    assert!(harness.query_by_label(&detail).is_some());
    harness.get_by_role_and_label(Role::Button, "Set a hotkey").click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Change folder").click();
    harness.run();
    assert_eq!(
        harness.state_mut().take_edits(),
        [
            Action::OpenSettings(SettingsSection::Hotkeys),
            Action::OpenSettings(SettingsSection::ClipFolder)
        ]
    );
}

#[test]
fn a_search_that_matches_nothing_says_so_and_clears() {
    let scratch = Scratch::new("no-match");
    support::write_clips(&scratch.paths(), 1..=3);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    search(&mut harness, "ancient");
    assert_eq!(cards(&harness), [], "no card matches");
    assert!(harness.query_by_label("No clips match").is_some());
    let detail = "No clip matches \u{201c}ancient\u{201d}.";
    assert!(harness.query_by_label(detail).is_some(), "it names the search");
    way(&harness, "Clear search").click();
    settle(&mut harness);
    assert_eq!(cards(&harness).len(), 3, "the clips are back");
    assert!(!harness.state().library.filter().is_searching());
}

#[test]
fn a_search_in_the_favourites_that_matches_nothing_offers_each_way_back() {
    let scratch = Scratch::new("no-match-scope");
    let paths = scratch.paths();
    support::write_clips(&paths, 1..=2);
    Clip::new(3).titled(Some("Ancient retake")).write(&paths);
    Clip::new(4).favourite().write(&paths);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    only_favourites(&mut harness);
    search(&mut harness, "ancient");
    let detail = "No clip matches Favourites and \u{201c}ancient\u{201d}.";
    assert!(harness.query_by_label(detail).is_some(), "it names the filter and the search");
    assert!(harness.query_by_role_and_label(Role::Button, "Clear search").is_some());
    way(&harness, "Not only favourites").click();
    settle(&mut harness);
    let shown: Vec<u128> = cards(&harness).iter().map(|(clip, _)| clip.as_u128()).collect();
    assert_eq!(shown, [3], "the search over all clips");
    assert!(!harness.state().library.filter().favourites);
}

#[test]
fn the_favourites_scope_without_a_favourite_leads_back_to_all_clips() {
    let scratch = Scratch::new("no-favourites");
    support::write_clips(&scratch.paths(), 1..=3);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    only_favourites(&mut harness);
    assert!(harness.query_by_label("No favourites yet").is_some());
    let detail = "Star a clip with F or its star to keep it here.";
    assert!(harness.query_by_label(detail).is_some(), "it says how a clip gets here");
    way(&harness, "Show all clips").click();
    settle(&mut harness);
    assert_eq!(cards(&harness).len(), 3);
}

#[test]
fn a_clip_that_cannot_play_says_why_and_where_and_opens_its_folder_not_the_clip() {
    let scratch = Scratch::new("broken");
    let paths = scratch.paths();
    support::write_clips(&paths, [1, 3]);
    let entry = Clip::new(2).cut_short().write(&paths);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    let folder = entry.video_path.parent().unwrap().to_path_buf();
    let reason = format!(
        "can't play: The file ends early; its recording did not finish. In {}",
        folder.display()
    );
    let label = harness.get_by_label_contains("Round 2,").accesskit_node().label().unwrap();
    assert!(label.ends_with(&reason), "{label}");
    let open_folder = harness.get_by_role_and_label(Role::Button, "Open folder");
    assert!(drawn(&harness, 2).rect.contains_rect(open_folder.rect()), "on the picture");
    open_folder.click();
    harness.run();
    let card = support::card_rect(&harness, 2);
    click_at(&mut harness, pos2(card.left() + 8.0, card.bottom() - 4.0));
    harness.step();
    harness.run();
    assert_eq!(harness.state_mut().take_edits(), [Action::OpenFolder(folder)], "no open");
    assert_eq!(harness.state().library.overlay(), None, "no preview of a clip that cannot play");
    assert_eq!(harness.state().preview.shown, None);
    assert_eq!(
        harness.query_all_by_label("Open folder").count(),
        1,
        "the tiles that play have none"
    );
    let playing = harness.get_by_label_contains("Round 1,").accesskit_node().label().unwrap();
    assert!(!playing.contains("can't play"), "{playing}");
}

/// Clips whose titles, game names and events are as long as the user's get, a favourite and one
/// that cannot play.
fn long_library(scratch: &Scratch) {
    let paths = scratch.paths();
    let long = "Ancient overtime, the 1v4 clutch on B site after the bomb was planted with four seconds left";
    Clip::new(1).titled(Some(long)).valued("clutch", 4).write(&paths);
    Clip::new(2).titled(None).with(&["headshot"; 9]).write(&paths);
    Clip::new(3)
        .of("a-game-with-a-very-long-name-that-no-card-can-hold-in-its-meta-line")
        .kind(ClipKind::Recording)
        .write(&paths);
    Clip::new(4)
        .of("the-finals")
        .titled(None)
        .with(&["revive", "assist"])
        .favourite()
        .write(&paths);
    Clip::new(5).titled(Some(long)).favourite().write(&paths);
    Clip::new(6).cut_short().write(&paths);
    support::write_clips(&paths, 7..=12);
}

#[test]
fn cut_text_tells_its_full_wording_and_nothing_overlaps() {
    let scratch = Scratch::new("clip-check");
    long_library(&scratch);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    assert_eq!(clip_check::inspect(&mut harness), Vec::<String>::new());
    assert_eq!(clip_check::untold_elisions(&mut harness), Vec::<String>::new());
}

#[test]
fn the_grid_and_the_states_hold_at_every_window_of_the_audit() {
    let scratch = Scratch::new("clip-audit");
    long_library(&scratch);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    let mut findings = clip_audit::audit(&mut harness, "grid", &clip_audit::WINDOWS);
    clip_audit::resize(&mut harness, clip_audit::WINDOWS[2]);
    search(&mut harness, "a search as long as one gets when the user pastes a whole sentence");
    findings.extend(clip_audit::audit(&mut harness, "no match", &clip_audit::WINDOWS));
    let empty = Scratch::new("clip-audit-empty");
    let mut harness = support::harness(App::new(&empty, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    findings.extend(clip_audit::audit(&mut harness, "no clips yet", &clip_audit::WINDOWS));
    assert_eq!(findings, Vec::<String>::new());
}
