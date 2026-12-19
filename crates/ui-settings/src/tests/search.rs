//! Walkthroughs of the sidebar's search: it finds rows on every page from the table the pages draw,
//! their controls work in the results, a game page's rows lead there, and a query that finds
//! nothing says so.

use bsp_model::settings::Settings;
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::kittest::Queryable;

use super::Settle as _;
use super::{Scratch, harness, press, saved, search, settle, shows};
use crate::{Action, Page};

const AREA: Vec2 = vec2(1212.0, 900.0);

#[test]
fn the_search_finds_rows_on_every_page_and_their_controls_work() {
    let scratch = Scratch::new("search-rows");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    let page = harness.state().page();
    assert_eq!(page.finds(""), Page::ALL.to_vec(), "every page while it is empty");
    assert_eq!(page.finds("mic"), [Page::Audio], "the microphone lives in Audio");
    assert_eq!(page.finds("Folder"), [Page::Storage, Page::Export], "case does not matter");
    assert_eq!(page.finds("hotkey"), [Page::Keys], "a row's other words find it");
    search(&mut harness, "mic");
    assert!(harness.query_by_role_and_label(Role::Heading, "Search results").is_some());
    assert!(harness.query_by_role_and_label(Role::Label, "Audio, Tracks").is_some());
    assert!(harness.query_by_role_and_label(Role::Heading, "Recording").is_none());
    press(&mut harness, Role::Switch, "Microphone");
    settle(&mut harness);
    assert!(saved(&scratch).audio.microphone, "a result's switch switches the setting");
}

#[test]
fn a_game_pages_row_leads_to_games_and_a_query_without_rows_says_so() {
    let scratch = Scratch::new("search-games");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    search(&mut harness, "cooldown");
    assert_eq!(harness.state().page().finds("cooldown"), [Page::Games]);
    press(&mut harness, Role::Button, "Open Games for Pause between clips");
    harness.run_settled();
    assert_eq!(harness.state().actions.last(), Some(&Action::Open(Page::Games)));
    search(&mut harness, "zzz");
    assert!(shows(&harness, "No setting matches \u{201c}zzz\u{201d}."));
    assert_eq!(harness.state().page().finds("zzz"), [], "no page has a hit");
    // The targets are found by the words the games declare, which no row of the table holds.
    for word in ["one-tap", "Highscore"] {
        assert_eq!(harness.state().page().finds(word), [Page::Games], "{word}");
    }
}
