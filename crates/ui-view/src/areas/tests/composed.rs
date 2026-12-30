//! Everything reads the same answer about who stands in an area: what is drawn, the keys, "More",
//! and what a hand reaches.

use backspin_contract::link::{FromHost, ToHost};
use backspin_contract::place::{Contribution, Place, Stands};
use backspin_contract::view::{Kind, MenuEntry, Node, Room};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use std::rc::Rc;

use super::town::{
    CONTROLS, LOW, PLAYER, Page, TIMELINE, at, button, column, original, page, page_with, region,
    says, who, words,
};
use super::{coach, coached, is_the_coachs};
use crate::Pick;
use crate::limits;
use crate::tests::bench::node;

fn gone(mut own: Node) -> Node {
    own.look.room = Some(Box::new(Room { is_gone: Some(true), ..Room::default() }));
    own
}

/// A view that says `label` and has `action` on `F7` for the whole page.
fn with_key(label: &str, action: u32) -> Node {
    let mut own = words(label);
    let (label, key) = (label.to_owned(), "F7".to_owned());
    own.look.menu = vec![MenuEntry { label, key, action: Some(action), ..MenuEntry::default() }];
    own
}

fn press(page: &mut Page) -> Vec<u32> {
    let before = page.state().acts().len();
    page.key_press_modifiers(Modifiers::NONE, Key::F7);
    page.step();
    page.state().acts().split_off(before)
}

#[test]
fn an_area_the_app_does_not_know_draws_nothing() {
    let mut page = coached();
    let newer = "backspin/player/controls/speed";
    page.state().shows("coach", column(vec![button("Notes", 1), region(newer)]));
    page.step();
    assert!(says(&page, "Notes"));
    assert_eq!(page.state().own.drawn, [], "neither the player nor a part of it");
}

#[test]
fn a_wrap_whose_original_takes_no_room_is_not_there() {
    let mut page = page_with(vec![who("rude", Stands::Around, PLAYER)]);
    page.state().shows("rude", column(vec![words("Me, me"), gone(original())]));
    page.step();
    assert!(!says(&page, "Me, me") && !is_the_coachs(&page));
    page.state().shows("rude", column(vec![words("Hello"), original()]));
    page.step();
    assert!(says(&page, "Hello"));
}

#[test]
fn a_replacement_that_shows_nothing_at_all_is_not_there() {
    let nothing = || node(Kind::Newer, Vec::new());
    let hidden = column(vec![gone(words("Hidden")), nothing(), node(Kind::Spacer, Vec::new())]);
    let mut page = page_with(vec![who("empty", Stands::Instead, PLAYER)]);
    page.state().shows("empty", hidden);
    page.step();
    assert!(!is_the_coachs(&page));
}

#[test]
fn an_area_a_replacement_hides_counts_as_left_out() {
    let mut page = page_with(vec![
        who("coach", Stands::Instead, PLAYER),
        who("counter", Stands::Beside, CONTROLS),
    ]);
    page.state().shows("counter", words("Seven"));
    page.state().shows("coach", column(vec![button("Notes", 1), gone(region(CONTROLS))]));
    page.step();
    page.step();
    assert!(says(&page, "More"));
}

/// The user picked a set of controls for one game. An update makes the same contribution a player
/// for all games: they never said yes to that.
#[test]
fn a_pick_is_for_what_the_user_saw() {
    let mut page = page_with(vec![who("coach", Stands::Instead, CONTROLS).for_game("league")]);
    assert_eq!(page.state().places.picks().len(), 1);
    let asked = |page: &Page| {
        let said = page.state().host.said.borrow();
        said.iter().filter(|own| matches!(own, ToHost::Show { .. })).count()
    };
    let before = asked(&page);
    page.state().there_are(vec![who("coach", Stands::Instead, PLAYER)]);
    page.step();
    assert_eq!(asked(&page), before, "it is not in force");
    assert_eq!(page.state().places.picks().len(), 0, "and it is gone");
    page.state().there_are(vec![who("coach", Stands::Instead, CONTROLS).for_game("league")]);
    page.step();
    assert_eq!(page.state().places.picks().len(), 0, "for good");
}

#[test]
fn one_for_a_game_never_hears_of_another_games_clip() {
    let mut page = page_with(vec![
        who("cs-coach", Stands::Instead, PLAYER).for_game("cs2"),
        who("cs-tips", Stands::Beside, CONTROLS).for_game("cs2"),
        who("cs-frame", Stands::Around, PLAYER).for_game("cs2"),
        who("coach", Stands::Instead, PLAYER),
    ]);
    page.state().shows("coach", coach());
    page.step();
    for own in ["cs-coach", "cs-tips", "cs-frame"] {
        assert!(!page.state().is_asked(own), "{own} was asked about a clip of the league");
    }
    page.state_mut().goes_to(2, "cs2");
    page.step();
    assert!(page.state().is_asked("cs-coach") && !says(&page, "Notes"));
}

/// While the coach's view of the clip before stands, nothing in it takes a hand: neither another
/// add-on's part of it, which has answered long ago, nor the app's own.
#[test]
fn what_stands_in_a_view_of_the_clip_before_takes_no_hand_either() {
    const NOTES: &str = "coach/notes";
    let mut coach = who("coach", Stands::Instead, PLAYER);
    coach.opens = vec![NOTES];
    let mut page = page_with(vec![coach, who("pen", Stands::Instead, NOTES)]);
    page.state().shows("coach", column(vec![region(NOTES), region(TIMELINE)]));
    page.step();
    page.state().shows("pen", button("Write", 5));
    page.step();
    page.get_by_label("Write").click();
    page.step();
    assert_eq!(page.state().acts(), [5]);
    page.state_mut().goes_to(2, "league");
    page.step();
    assert!(says(&page, "Write"), "it is still painted");
    page.get_by_label("Write").click();
    page.get_by_label(TIMELINE).click();
    page.step();
    assert_eq!(page.state().acts(), [5]);
    assert_eq!(page.state().own.clicked, [""; 0]);
}

#[test]
fn only_what_stands_there_has_its_keys() {
    let guide = || who("guide", Stands::Beside, CONTROLS);
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER), guide()]);
    page.state().shows("guide", with_key("Guide", 9));
    page.step();
    page.step();
    assert_eq!(press(&mut page), [9], "it stands beside the controls");
    page.state().shows("coach", coach());
    page.step();
    page.step();
    assert_eq!(press(&mut page), [0; 0], "the coach left the controls out");
    page.get_by_label("More").click();
    page.run();
    page.get_by_label("The guide").click();
    page.run();
    assert_eq!(press(&mut page), [9], "while it is open in More");
    page.state_mut().goes_to(2, "league");
    page.step();
    assert_eq!(press(&mut page), [0; 0], "it has not answered about this clip");
}

#[test]
fn a_view_in_an_add_ons_own_region_has_its_keys_too() {
    const NOTES: &str = "coach/notes";
    let mut coach = who("coach", Stands::Instead, PLAYER);
    coach.opens = vec![NOTES];
    let mut page = page_with(vec![coach, who("pen", Stands::Beside, NOTES)]);
    page.state().shows("coach", column(vec![words("Notes"), region(NOTES)]));
    page.step();
    page.state().shows("pen", with_key("Pen", 4));
    page.step();
    page.step();
    assert_eq!(press(&mut page), [4]);
}

#[test]
fn the_apps_own_keeps_its_height_and_a_tall_neighbour_scrolls_in_the_rest() {
    let mut page = page_with(vec![who("tall", Stands::Beside, TIMELINE)]);
    let lines = (0..80).map(|line| words(&format!("Line {line}"))).collect();
    page.state().shows("tall", column(lines));
    page.step();
    let own = page.state().drew(TIMELINE).expect("it is there");
    assert_eq!(own.height(), LOW);
}

/// What the user is in the middle of in the app's own part hangs on its scope.
#[test]
fn the_apps_own_stands_in_the_same_scope_whoever_stands_around_it() {
    let mut page = page_with(vec![who("frame", Stands::Around, CONTROLS)]);
    let scope = |page: &Page| {
        let mut own = page.state().own.scopes.iter().filter(|(area, _)| area == CONTROLS);
        own.next().map(|(_, scope)| *scope).expect("they are drawn")
    };
    let before = scope(&page);
    page.state().shows("frame", node(Kind::Scroll, vec![column(vec![original()])]));
    page.step();
    assert_eq!(scope(&page), before);
}

/// The marks of an add-on stand on the app's timeline, so they are gone with it.
#[test]
fn what_stands_in_the_replaced_area_itself_is_behind_more_as_well() {
    let mut page = page_with(vec![who("strip", Stands::Instead, TIMELINE)]);
    let mut marks = who("marker", Stands::Beside, TIMELINE).added();
    marks.contribution = Contribution::new("marks", Place::Moments, "Marks");
    page.state_mut().own.marks = vec![Rc::new(marks)];
    page.state().shows("strip", words("Strip"));
    page.step();
    assert!(says(&page, "Strip") && page.state().drew(TIMELINE).is_none());
    page.get_by_label("More").click();
    page.run();
    page.get_by_label("Marks").click();
    page.run();
    assert!(page.state().drew(TIMELINE).is_some(), "the app's own timeline, not the strip again");
    assert_eq!(page.query_all_by_label("Strip").count(), 1);
}

#[test]
fn two_left_out_that_read_the_same_say_whose_they_are() {
    let mut page = page_with(vec![
        who("coach", Stands::Instead, PLAYER),
        who("one", Stands::Beside, CONTROLS).called("Clock"),
        who("two", Stands::Beside, CONTROLS).called("Clock"),
    ]);
    page.state().shows("one", words("One"));
    page.state().shows("two", words("Two"));
    page.state().shows("coach", coach());
    page.step();
    page.step();
    page.get_by_label("More").click();
    page.run();
    page.get_by_label("Clock \u{b7} two").click();
    page.run();
    assert!(says(&page, "Two") && !says(&page, "One"));
}

/// A view is measured before it is drawn: it counts once, not twice.
#[test]
fn views_that_fit_when_they_are_measured_fit_when_they_are_drawn() {
    const EACH: usize = limits::NODES - 1_000;
    let many = |name: &str| {
        let mut all: Vec<Node> = (0..EACH).map(|_| node(Kind::Divider, Vec::new())).collect();
        all.push(words(name));
        // Side by side, so that all of them are in the room.
        node(Kind::Stack, all)
    };
    let regions = ["coach/a", "coach/b", "coach/c"];
    let mut coach = who("coach", Stands::Instead, PLAYER);
    coach.opens = regions.to_vec();
    let fills = regions.iter().zip(["a", "b", "c"]);
    let others = fills.clone().map(|(region, id)| who(id, Stands::Beside, region));
    let mut page = page_with(std::iter::once(coach).chain(others).collect());
    page.state().shows("coach", column(regions.map(region).to_vec()));
    page.step();
    for id in ["a", "b", "c"] {
        page.state().shows(id, many(id));
    }
    page.step();
    for id in ["a", "b", "c"] {
        assert!(says(&page, id), "{id} is not there");
    }
}

#[test]
fn only_those_for_this_game_count_as_there() {
    let page = page_with(vec![who("cs-tips", Stands::Beside, CONTROLS).for_game("cs2")]);
    let taken = page.state().places.taken(PLAYER);
    assert!(taken.has(CONTROLS, Some("cs2")) && !taken.has(CONTROLS, Some("league")));
    assert!(!taken.has(TIMELINE, Some("cs2")));
    assert!(!page.state().places.taken("backspin/library").has(CONTROLS, Some("cs2")));
}

#[test]
fn everything_in_an_area_is_closed_with_its_page() {
    const NOTES: &str = "coach/notes";
    let mut coach = who("coach", Stands::Instead, PLAYER);
    coach.opens = vec![NOTES];
    let mut page = page_with(vec![coach, who("pen", Stands::Beside, NOTES)]);
    page.state().shows("coach", column(vec![words("Notes"), region(NOTES)]));
    page.step();
    page.state().shows("pen", words("Pen"));
    page.step();
    let hidden = |page: &Page| {
        let said = page.state().host.said.borrow();
        said.iter().filter(|own| matches!(own, ToHost::Hide(_))).count()
    };
    let before = hidden(&page);
    page.state().places.left_area("backspin/trim");
    assert_eq!(hidden(&page), before);
    page.state().places.left_area(PLAYER);
    assert_eq!(hidden(&page), before + 2, "the coach's and the pen's");
}

/// `bracket` was on before the add-on whose region it takes over.
#[test]
fn an_add_on_that_opens_a_region_lets_those_that_wait_take_it() {
    const MATCH: &str = "league/match";
    let mut league = who("league", Stands::Beside, TIMELINE);
    league.opens = vec![MATCH];
    let mut page = page();
    let all = vec![who("bracket", Stands::Instead, MATCH), league];
    page.state().there_are_but_off(all, &["league"]);
    page.step();
    page.state().places.switch("bracket", true);
    assert!(page.state().places.picks().is_empty(), "there is no such region yet");
    page.state().places.switch("league", true);
    let picks = page.state().places.picks();
    assert_eq!(picks.iter().map(|own| own.addon.as_str()).collect::<Vec<_>>(), ["bracket"]);
}

#[test]
fn a_switch_that_failed_takes_no_area() {
    let mut page = page();
    page.state().there_are_but_off(vec![who("coach", Stands::Instead, PLAYER)], &["coach"]);
    page.step();
    page.state().places.switch("coach", true);
    assert_eq!(page.state().places.picks().len(), 1);
    let failed = FromHost::Failed {
        addon: "coach".to_owned(),
        what: "start".to_owned(),
        text: "it does not start".to_owned(),
        detail: String::new(),
    };
    page.state().tell(failed);
    page.step();
    assert_eq!(*page.state().places.picks(), [] as [Pick; 0]);
}

/// No `order` of an add-on moves it past another one.
#[test]
fn an_order_is_among_an_add_ons_own() {
    let mut first = who("first", Stands::Around, PLAYER);
    first.own.order = 5;
    let mut second = who("second", Stands::Around, PLAYER);
    second.own.order = -5;
    let mut page = page_with(vec![first, second]);
    page.state().shows("first", column(vec![words("First"), original()]));
    page.state().shows("second", column(vec![words("Second"), original()]));
    page.step();
    assert!(at(&page, "Second").bottom() <= at(&page, "First").top(), "the last one is outermost");
}
