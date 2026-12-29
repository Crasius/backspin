//! Pages of several games that are one to the user (`host::pages`), with the host played by the
//! test: one tab, and a switch between the games on the page.

use backspin_contract::link::{AddonState, FromHost, ToHost};
use backspin_contract::op::{Op, Target};
use backspin_contract::place::{Content, Contribution, Does, Place, Topic};
use egui::accesskit::{Role, Toggled};
use egui::{Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::host_walkthrough::{LARGE, SMALL, click, start, words};
use super::{Stage, shots_on};
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::Page;
use crate::app::ui_state::UiState;

/// In the order of the add-ons, and so of the navigation.
const GAMES: [(&str, &str); 3] =
    [("league", "League of Legends"), ("cs2", "Counter-Strike 2"), ("valorant", "VALORANT")];

/// Every add-on, and the first `count` of [`GAMES`] with matches.
fn with_matches(count: usize) -> FakeHost {
    let mut addons: Vec<AddonState> = fake::addons();
    // The played history of all games would stand beside them.
    addons[0].package.setup.contributions.remove(0);
    for (id, _) in GAMES {
        let own = addons.iter_mut().find(|addon| addon.package.id == id).unwrap();
        own.package.setup.contributions.push(Contribution {
            group: Some(Topic::Named("matches".to_owned())),
            does: Does::Asks,
            ..Contribution::new("matches", Place::Page, "Matches")
        });
    }
    let host = GAMES.iter().take(count).fold(FakeHost::new(addons), |host, (id, name)| {
        host.with_view(&format!("{id}/matches"), words(&format!("Won in {name}")))
    });
    GAMES
        .iter()
        .skip(count)
        .fold(host, |host, (id, _)| host.with_content(&format!("{id}/matches"), Content::Nothing))
}

/// The names on the switch, and the one that is chosen.
fn games(stage: &Stage) -> (Vec<String>, Option<String>) {
    let parts = stage.harness.query_all_by_role(Role::RadioButton);
    let mut all = (Vec::new(), None);
    for part in parts {
        let node = part.accesskit_node();
        let name = node.label().unwrap_or_default();
        if node.is_selected() == Some(true) || node.toggled() == Some(Toggled::True) {
            all.1 = Some(name.clone());
        }
        all.0.push(name);
    }
    all
}

fn tabs(stage: &Stage) -> usize {
    stage.harness.query_all_by_role_and_label(Role::Tab, "Matches").count()
}

fn shows(stage: &Stage, name: &str) -> bool {
    stage.harness.query_by_label(&format!("Won in {name}")).is_some()
}

#[test]
fn the_matches_of_several_games_are_one_page_with_a_switch() {
    let mut stage = start("shared-page", &with_matches(2), &UiState::default());
    assert_eq!(tabs(&stage), 1, "one entry for both");
    click(&mut stage, Role::Tab, "Matches");
    assert!(shows(&stage, "League of Legends"));
    let both = vec!["League of Legends".to_owned(), "Counter-Strike 2".to_owned()];
    assert_eq!(
        games(&stage),
        (both, Some("League of Legends".to_owned())),
        "in the navigation's order"
    );

    click(&mut stage, Role::RadioButton, "Counter-Strike 2");
    assert!(shows(&stage, "Counter-Strike 2") && !shows(&stage, "League of Legends"));
    stage.open(Page::Library);
    click(&mut stage, Role::Tab, "Matches");
    assert!(shows(&stage, "Counter-Strike 2"), "the game that was open last");

    let left = stage.harness.state().ui_state.clone();
    drop(stage);
    let mut stage = start("shared-page-again", &with_matches(2), &left);
    click(&mut stage, Role::Tab, "Matches");
    assert!(shows(&stage, "Counter-Strike 2"), "after a start too");
    drop(stage);
    // Its matches are gone since.
    let mut stage = start("shared-page-gone", &with_matches(1), &left);
    click(&mut stage, Role::Tab, "Matches");
    assert!(shows(&stage, "League of Legends"));
}

#[test]
fn a_game_alone_has_no_switch_and_no_game_no_entry() {
    let mut stage = start("shared-page-one", &with_matches(1), &UiState::default());
    click(&mut stage, Role::Tab, "Matches");
    assert!(shows(&stage, "League of Legends"));
    assert_eq!(games(&stage), (Vec::new(), None));
    drop(stage);
    let stage = start("shared-page-none", &with_matches(0), &UiState::default());
    assert_eq!(tabs(&stage), 0);
}

/// As the menu of a Counter-Strike clip leads to its match, while the page stood at League.
#[test]
fn a_link_to_another_games_match_moves_the_switch() {
    let host = with_matches(2);
    let mut stage = start("shared-page-link", &host, &UiState::default());
    click(&mut stage, Role::Tab, "Matches");
    stage.open(Page::Library);
    let op = Op::Open(Target::Page("matches".to_owned()));
    host.say(FromHost::Ask { ask: 7, addon: "cs2".to_owned(), op });
    stage.settle();
    assert!(shows(&stage, "Counter-Strike 2"));
    assert_eq!(games(&stage).1.as_deref(), Some("Counter-Strike 2"));
    let is_done = |told: &ToHost| matches!(told, ToHost::Answer { ask: 7, result: Ok(_) });
    assert!(host.take_told().iter().any(is_done));
    stage.open(Page::Library);
    click(&mut stage, Role::Tab, "Matches");
    assert!(shows(&stage, "Counter-Strike 2"), "and it is the last one now");
}

/// The names stand whole in the smallest window too, and in a list where they have no room.
#[test]
fn the_switch_has_room_at_every_size() {
    let mut stage = start("shared-page-sizes", &with_matches(3), &UiState::default());
    click(&mut stage, Role::Tab, "Matches");
    let narrow: Vec2 = vec2(340.0, SMALL.y);
    for (size, name) in [(LARGE, "large"), (SMALL, "small"), (narrow, "narrow")] {
        stage.harness.set_size(size);
        stage.settle();
        if size != narrow {
            assert_eq!(games(&stage).0.len(), 3);
            stage.check_frame();
        }
        if shots_on() {
            shots::save(&mut stage.harness, &format!("shared-page-{name}")).unwrap();
        }
    }
    assert_eq!(games(&stage).0, Vec::<String>::new());
    assert!(stage.harness.query_by_role_and_label(Role::ComboBox, "Game").is_some());
}
