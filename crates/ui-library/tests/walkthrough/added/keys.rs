//! The keys of the entries an add-on makes for each clip, while no menu is open.

use backspin_contract::clip::ClipId as Id;
use backspin_contract::link::About;
use backspin_contract::place::{Content, Contribution, Does, Place};
use backspin_contract::view::MenuEntry;
use bsp_model::settings::Theme;
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_library::logic::filter::Filter;

use super::menu::{acted, items, open_menu};
use super::{BOARD, stage_of};
use crate::host::{Host, adds};
use crate::support::App;

fn way(label: &str, key: &str, action: u32) -> MenuEntry {
    let (label, key) = (label.to_owned(), key.to_owned());
    MenuEntry { label, key, action: Some(action), ..MenuEntry::default() }
}

/// What the cloud has for `clip`: a link in two sizes, and a list that takes no clip now.
fn links(host: &Host, clip: u128) {
    let small = MenuEntry { entries: vec![way("Small", "Ctrl+M", 5)], ..way("Share link", "", 4) };
    let list = MenuEntry {
        disabled_because: Some("It is full".to_owned()),
        ..way("Add to the list", "Ctrl+J", 6)
    };
    host.show("cloud", "link", About::Clips(vec![Id(clip)]), Content::Menu(vec![small, list]));
}

fn stage() -> (Harness<'static, App>, Host, impl Sized) {
    let host = Host::default();
    links(&host, 2);
    let link = Contribution {
        does: Does::Asks,
        one_clip: true,
        key: Some("Ctrl+L".to_owned()),
        ..adds("link", Place::ClipMenu, "Links", None)
    };
    stage_of((host, vec![("cloud", vec![link])]), Filter::default(), Theme::Dark, BOARD)
}

fn comes_to(harness: &mut Harness<'_, App>, clip: &str) {
    harness.get_by_label_contains(clip).focus();
    harness.run();
}

fn press(harness: &mut Harness<'_, App>, key: Key) {
    harness.key_press_modifiers(Modifiers::COMMAND, key);
    harness.run();
}

/// Regression: the menu showed the keys of these entries, and they did nothing once it was closed.
#[test]
fn the_keys_of_entries_that_are_made_for_the_clip_work_without_the_menu() {
    let (mut harness, host, _scratch) = stage();
    comes_to(&mut harness, "Round 2,");
    press(&mut harness, Key::M);
    assert_eq!(host.take_done(), [acted("link", 2, 5)]);
    press(&mut harness, Key::L);
    assert_eq!(host.take_done(), [acted("link", 2, 4)], "the key of all of them is the first's");
    press(&mut harness, Key::J);
    assert_eq!(host.take_done(), [], "what cannot be picked rests");

    comes_to(&mut harness, "Round 1,");
    press(&mut harness, Key::M);
    assert_eq!(host.take_done(), [], "nothing is known of this clip yet");
    links(&host, 1);
    harness.run();
    press(&mut harness, Key::M);
    assert_eq!(host.take_done(), [acted("link", 1, 5)]);
}

#[test]
fn an_add_on_is_asked_where_the_keyboard_rests_and_again_as_the_menu_opens() {
    let (mut harness, host, _scratch) = stage();
    let about = About::Clips(vec![Id(2)]);
    let key = |pressed| Event::Key {
        key: Key::ArrowRight,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    harness.event(key(true));
    harness.step();
    comes_to(&mut harness, "Round 2,");
    assert_eq!(host.asks("link", &about), 0, "the user walks on while the key is held");
    harness.event(key(false));
    harness.run();
    harness.run();
    assert_eq!(host.asks("link", &about), 1);
    open_menu(&mut harness, "Round 2,");
    assert!(items(&harness).iter().any(|own| own == "Share link"));
    assert_eq!(host.asks("link", &about), 2, "it hears of every opening");
}
