//! The pages in German: the same clip audit, labels, keyboard reach and widths as in English
//! (`super::audit`, `super::widths`), the dialogs, the overlay page and the search, and everything
//! the page keeps in words following a switch of the language and back. With `BSP_SHOTS` set each
//! page and dialog is shot as `settings-german-<name>`.

use bsp_i18n::{LANGUAGES, Language, kept, set_language};
use bsp_ipc::Notice;
use bsp_model::game::{Discovery, GameId, GameStore};
use bsp_model::settings::{HotkeyAction, Settings, SharpRegion};
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::clip_audit::{self, WINDOWS};
use ui_theme::test_support::shots;

use super::{
    LONG_GAME, Scratch, Settle as _, State, audit, detected_game, feed_long_data, harness,
    long_settings, press, screen_problem, search, settle, show_page, shows, widths,
};
use crate::logic::fields::{Field, FieldMessage};
use crate::ui::about::activity::Dialog;
use crate::ui::bind::{input, overlay, regions};
use crate::ui::games::add;
use crate::{Level, Page};

const AREA: Vec2 = vec2(1280.0, 800.0);

fn speak_german() {
    set_language(Language::of_tag("de").expect("German is a language of the app"));
}

fn speak_english() {
    set_language(&LANGUAGES[0]);
}

#[test]
fn every_section_fits_in_german() {
    speak_german();
    let findings = audit::sections();
    speak_english();
    assert!(findings.is_empty(), "{findings:#?}");
}

#[test]
fn every_field_has_a_visible_label_in_german() {
    speak_german();
    audit::labels();
    speak_english();
}

#[test]
fn the_keyboard_reaches_every_control_in_german() {
    speak_german();
    audit::keyboard();
    speak_english();
}

#[test]
fn the_pages_fill_every_window_width_in_german() {
    speak_german();
    widths::general("-german");
    widths::dropdowns("-german");
    speak_english();
}

/// The page with long values, on a graphics card that takes sharper regions, and a region to edit.
fn long(scratch: &Scratch) -> Harness<'static, State> {
    let mut start = long_settings(scratch);
    let _marked = start.recording.sharp_regions.push(SharpRegion::CENTRE);
    let mut harness = harness(scratch, start, AREA);
    feed_long_data(harness.state_mut().page_mut());
    let page = harness.state_mut().page_mut();
    let mut gpus = page.gpus().expect("the long values bring graphics cards").to_vec();
    for gpu in &mut gpus {
        gpu.encode.regions = true;
    }
    page.on_notice(&Notice::Gpus(gpus));
    let seen = detected_game(LONG_GAME, Discovery::Store(GameStore::Ubisoft), true);
    page.on_notice(&Notice::DetectedGames(vec![seen]));
    harness.run_settled();
    harness
}

/// Brings one screen up over the page.
type Open = fn(&mut Harness<'_, State>);

const SCREENS: [(&str, Page, Open); 9] = [
    ("activity", Page::About, |harness| {
        harness.state_mut().page_mut().view.activity = Dialog::Opening;
    }),
    ("licences", Page::About, |harness| {
        harness.state_mut().page_mut().view.licences.open_list();
    }),
    ("licence", Page::About, |harness| {
        harness.state_mut().page_mut().view.licences.open_own();
    }),
    ("add-a-game", Page::Games, |harness| {
        let ctx = harness.ctx.clone();
        add::open(harness.state_mut().page_mut(), &ctx);
    }),
    ("regions", Page::Recording, |harness| press(harness, Role::Button, regions::EDIT.get())),
    ("keys-to-record", Page::Recording, |harness| {
        press(harness, Role::Button, input::EDIT.get());
    }),
    ("overlay", Page::Recording, |harness| press(harness, Role::Button, overlay::EDIT.get())),
    ("search", Page::Recording, |harness| search(harness, "aufnahme")),
    ("search-without-a-hit", Page::Recording, |harness| search(harness, "zzz")),
];

/// The audit's findings on one of [`SCREENS`] at every window, and its shot.
fn screen((name, page, open): (&str, Page, Open)) -> Vec<String> {
    let scratch = Scratch::new("german-screens");
    let mut harness = long(&scratch);
    show_page(&mut harness, page);
    open(&mut harness);
    harness.run_settled();
    // The boards' picture has one size, which the smallest window holds in no language.
    let findings = clip_audit::audit(&mut harness, name, &WINDOWS[..6]);
    clip_audit::resize(&mut harness, WINDOWS[2]);
    shots::save(&harness, &format!("settings-german-{name}")).unwrap();
    findings
}

#[test]
fn every_dialog_and_the_overlay_page_fit_in_german() {
    speak_german();
    let findings: Vec<String> = std::thread::scope(|scope| {
        let screens = SCREENS.map(|shown| scope.spawn(move || screen(shown)));
        screens.into_iter().flat_map(|ran| ran.join().unwrap()).collect()
    });
    speak_english();
    assert!(findings.is_empty(), "{findings:#?}");
}

/// The words of every label the page shows.
fn labels(harness: &Harness<'_, State>) -> Vec<String> {
    let nodes = harness.query_all_by_role(Role::Label);
    nodes.filter_map(|node| node.accesskit_node().value()).collect()
}

/// Every page's labels.
fn read(harness: &mut Harness<'_, State>) -> [Vec<String>; Page::ALL.len()] {
    Page::ALL.map(|which| {
        show_page(harness, which);
        labels(harness)
    })
}

const REFUSED: Field = Field::Hotkey(HotkeyAction::SaveClip);

/// What the page keeps in words between frames: the log's last entry, a game's state, a field's
/// message and the microphone list's first entry.
fn kept_words(harness: &Harness<'_, State>) -> [String; 4] {
    let page = harness.state().page();
    let entry = page.activity().newest_first().next().map(|entry| entry.text.clone());
    let tile = page.texts.tile(&GameId::new("the-finals")).map(|tile| tile.status.0.clone());
    let refused = page.message(REFUSED).map(|message| message.text.clone());
    let microphone = page.microphones().entries.first().map(|(name, _)| name.clone());
    [entry, tile, refused, microphone].map(Option::unwrap)
}

#[test]
fn everything_the_page_keeps_in_words_follows_a_switch_and_back() {
    let scratch = Scratch::new("german-switch");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    let page = harness.state_mut().page_mut();
    page.on_notice(&Notice::Integrations(vec![screen_problem("the-finals", "no profile")]));
    page.messages.refuse(REFUSED, || FieldMessage::error(overlay::head::ALL_GAMES.get()));
    page.log(Level::Warning, kept!("folder.no_picker", why = "0x80004005"));
    settle(&mut harness);
    let pages = read(&mut harness);
    let english = kept_words(&harness);
    // The overlay page stays open over the switch.
    show_page(&mut harness, Page::Recording);
    press(&mut harness, Role::Button, overlay::EDIT.get());
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Link, "Back to Recording").is_some());

    speak_german();
    harness.run_settled();
    let back = harness.query_by_role_and_label(Role::Link, "Zurück zu Aufnahme");
    back.expect("the way back in German").click();
    harness.run_settled();
    assert!(shows(&harness, "Replay-Puffer"), "the page it opened from, in German");
    let german = kept_words(&harness);
    assert!(german[0].starts_with("Die Ordnerauswahl"), "the log: {}", german[0]);
    assert_eq!(german[2], "Alle Spiele", "the refusal of a key");
    assert_ne!(german[3], english[3], "the microphone list");
    assert_ne!(read(&mut harness), pages);

    speak_english();
    harness.run_settled();
    assert_eq!(kept_words(&harness), english);
    assert_eq!(read(&mut harness), pages, "nothing German stays");
}

#[test]
fn the_search_finds_a_row_by_its_german_and_its_english_words() {
    speak_german();
    let scratch = Scratch::new("german-search");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    for words in ["mikrofon", "microphone"] {
        assert_eq!(harness.state().page().finds(words), [Page::Audio], "{words}");
        search(&mut harness, words);
        assert!(harness.query_by_role_and_label(Role::Switch, "Mikrofon").is_some(), "{words}");
    }
    for words in ["tastenkürzel", "hotkey"] {
        assert!(harness.state().page().finds(words).contains(&Page::Keys), "{words}");
    }
    speak_english();
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Switch, "Microphone").is_some());
}
