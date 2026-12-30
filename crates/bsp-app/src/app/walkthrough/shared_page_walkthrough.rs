//! Pages of several add-ons that are one to the user (`host::pages`), with the host played by the
//! test: the matches of the games are one tab, the storages one item of the settings, each with a
//! switch between its pages.

use backspin_contract::group::{Group, Known, Step};
use backspin_contract::link::{AddonState, FromHost, ToHost};
use backspin_contract::op::{Op, Target};
use backspin_contract::place::{Content, Contribution, Does, Place};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;

use super::host_walkthrough::{LARGE, SMALL, click, press, start, words};
use super::{Stage, shots_on};
use crate::app::addons::fake as storages;
use crate::app::host::fake::{self, FakeHost};
use crate::app::nav::Page;
use crate::app::ui_state::UiState;

/// In the order of the add-ons, and so of the navigation.
const GAMES: [(&str, &str); 3] =
    [("league", "League of Legends"), ("cs2", "Counter-Strike 2"), ("valorant", "VALORANT")];

/// A group of Backspin's.
fn known(known: Known) -> Group {
    Group(vec![Step { key: known.key().to_owned(), ..Step::default() }])
}

/// Every add-on, and the first `count` of [`GAMES`] with matches.
fn with_matches(count: usize) -> FakeHost {
    let mut addons: Vec<AddonState> = fake::addons();
    // The played history of all games would stand beside them.
    addons[0].package.setup.contributions.remove(0);
    for (id, _) in GAMES {
        let own = addons.iter_mut().find(|addon| addon.package.id == id).unwrap();
        own.package.setup.contributions.push(Contribution {
            group: Some(known(Known::Matches)),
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
            shots::save(&stage.harness, &format!("shared-page-{name}")).unwrap();
        }
    }
    assert_eq!(games(&stage).0, Vec::<String>::new());
    assert!(stage.harness.query_by_role_and_label(Role::ComboBox, "Matches").is_some());
}

/// Three storages, whose pages name one group.
fn with_storages(is_ours: bool) -> FakeHost {
    let mut all = vec![
        storages::addon("s3-storage", "Private Cloud", ("Private Cloud", "cloud")),
        storages::share("network-share"),
        storages::addon("backspin-cloud", "Backspin Cloud", ("Backspin Cloud", "cloud")),
    ];
    for own in &mut all {
        own.is_ours = is_ours;
        for own in &mut own.package.setup.contributions {
            if own.place == Place::Settings {
                own.group = Some(known(Known::Uploads));
            }
        }
    }
    FakeHost::new(all)
}

fn has(stage: &Stage, role: Role, name: &str) -> bool {
    stage.harness.query_by_role_and_label(role, name).is_some()
}

/// The page of the settings that stands, by its add-on.
fn shown(stage: &Stage) -> String {
    let Page::OwnSettings(slot) = stage.page() else { panic!("an add-on's page of the settings") };
    stage.harness.state().host.name_of(slot).0.to_owned()
}

#[test]
fn the_storages_have_one_item_in_the_settings_and_a_switch() {
    let mut stage = start("shared-settings", &with_storages(true), &UiState::default());
    stage.open(Page::Addons);
    assert!(!has(&stage, Role::Button, "Private Cloud"), "no item of its own");
    click(&mut stage, Role::Button, "Uploads");
    assert_eq!(shown(&stage), "s3-storage");
    let (names, chosen) = games(&stage);
    assert_eq!(names, ["Private Cloud", "Network (NAS)", "Backspin Cloud"]);
    assert_eq!(chosen.as_deref(), Some("Private Cloud"));
    if shots_on() {
        shots::save(&stage.harness, "shared-settings").unwrap();
    }
    click(&mut stage, Role::RadioButton, "Backspin Cloud");
    assert_eq!(shown(&stage), "backspin-cloud");
    stage.open(Page::Addons);
    click(&mut stage, Role::Button, "Uploads");
    assert_eq!(shown(&stage), "backspin-cloud", "the one that was open last");

    // The search leads to each of them.
    stage.harness.state_mut().settings_query = "network".to_owned();
    stage.settle();
    assert!(!has(&stage, Role::Button, "Uploads"));
    click(&mut stage, Role::Button, "Network (NAS)");
    assert_eq!(shown(&stage), "network-share");
    stage.harness.state_mut().settings_query = "uploads".to_owned();
    stage.settle();
    assert!(has(&stage, Role::Button, "Private Cloud"), "by the word of the group too");
}

#[test]
fn one_storage_alone_keeps_its_own_item() {
    let mut all = with_storages(true).addons();
    all.truncate(1);
    let mut stage = start("shared-settings-one", &FakeHost::new(all), &UiState::default());
    stage.open(Page::Addons);
    click(&mut stage, Role::Button, "Private Cloud");
    assert_eq!(shown(&stage), "s3-storage");
    assert_eq!(games(&stage), (Vec::new(), None));
}

/// It is asked whether it is there, as a page of the navigation is.
#[test]
fn a_page_of_the_settings_that_has_nothing_to_show_is_no_item() {
    let mut all = with_storages(true).addons();
    all.truncate(2);
    let pages = &mut all[1].package.setup.contributions;
    let page = pages.iter_mut().find(|own| own.place == Place::Settings).unwrap();
    page.does = Does::Asks;
    let piece = format!("network-share/{}", page.id);
    let host = FakeHost::new(all).with_content(&piece, Content::Nothing);
    let mut stage = start("shared-settings-asks", &host, &UiState::default());
    stage.open(Page::Addons);
    assert!(has(&stage, Role::Button, "Private Cloud"), "nobody else is in its group");
    assert!(!has(&stage, Role::Button, "Uploads"));
    host.now_shows(&piece, words("The folder"));
    stage.settle();
    click(&mut stage, Role::Button, "Uploads");
    assert_eq!(games(&stage).0, ["Private Cloud", "Network (NAS)"]);
}

/// Regression: with the last other storage off, the two pages of the one that stays were two items
/// without a word that says what they belong to.
#[test]
fn two_pages_of_one_storage_stay_one_item() {
    let mut all = with_storages(true).addons();
    all.truncate(2);
    let own = &mut all[0].package.setup.contributions;
    let page = own.iter().find(|own| own.place == Place::Settings).unwrap().clone();
    own.push(Contribution { id: "rules".to_owned(), title: "Rules".to_owned(), ..page });
    let mut stage = start("shared-settings-two", &FakeHost::new(all), &UiState::default());
    stage.open(Page::Addons);
    click(&mut stage, Role::Button, "Uploads");
    assert_eq!(games(&stage).0, ["Private Cloud", "Rules", "Network (NAS)"]);

    stage.harness.state().host.places.switch("network-share", false);
    stage.settle();
    assert!(!has(&stage, Role::Button, "Rules"), "no item of its own");
    click(&mut stage, Role::Button, "Uploads");
    assert_eq!(games(&stage).0, ["Private Cloud", "Rules"]);
}

#[test]
fn the_command_search_says_the_group_before_the_page() {
    let mut all = with_storages(false).addons();
    // The search is there for an add-on that brings something to find.
    let command = Contribution::new("sync", Place::Command, "Sync now");
    all[0].package.setup.contributions.push(command);
    let mut stage = start("shared-commands", &FakeHost::new(all), &UiState::default());
    press(&mut stage, Modifiers::COMMAND, Key::K);
    stage.harness.event(egui::Event::Text("uploads net".to_owned()));
    stage.settle();
    press(&mut stage, Modifiers::NONE, Key::Enter);
    assert_eq!(shown(&stage), "network-share");
}
