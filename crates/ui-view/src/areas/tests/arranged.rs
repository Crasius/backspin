//! Those in a place stand to each other as the add-on says whose place it is, and nobody is lost.

use std::collections::BTreeMap;
use std::rc::Rc;

use backspin_contract::link::Condition;
use backspin_contract::place::{Content, Does, Stands};
use backspin_contract::view::{Arrange, Arranged, Kind, MenuEntry, Node, On};
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable;

use super::town::{
    PLAYER, Page, Who, at, button, column, original, owner, page, page_with, says, who, with, words,
};
use crate::limits::{self, Refused};
use crate::tests::bench::{node, on};

const MATCH: &str = "league/match";
/// More frames than a view stays open that nobody asks for.
const LONG: usize = 100;

fn arranged(how: Arrange) -> Node {
    said(Arranged { how, ..Arranged::default() }, Vec::new())
}

fn said(how: Arranged, tree: Vec<Node>) -> Node {
    node(Kind::Arranged(how), tree)
}

/// A tree of the add-on's own, made for those it knew.
fn own_tree(known: &[&str], tree: Node) -> Node {
    let known = known.iter().map(|own| (*own).to_owned()).collect();
    said(Arranged { known, ..Arranged::default() }, vec![tree])
}

fn guest(name: &str) -> Node {
    node(Kind::Guest(name.to_owned()), Vec::new())
}

fn titled(title: &str, own: Node) -> Node {
    node(Kind::Titled { title: title.to_owned() }, vec![own])
}

/// The page of the league, whose match says `how` the others in it stand.
fn league(page: Page, others: Vec<Who>, how: Node) -> Page {
    let mut page = page;
    let league = owner("league", &[MATCH]);
    page.state_mut().page = Some(league.added());
    page.state().there_are(std::iter::once(league).chain(others).collect());
    page.step();
    shows(&mut page, how);
    page
}

fn shows(page: &mut Page, how: Node) {
    let own = with(MATCH, vec![words("Scoreboard"), how]);
    page.state().shows("league", column(vec![own, words("End")]));
    page.step();
}

fn beside(id: &'static str) -> Who {
    who(id, Stands::Beside, MATCH)
}

/// One that says itself whether it is there.
fn that_says(id: &'static str) -> Who {
    let mut own = beside(id);
    own.own.does = Does::Asks;
    own
}

/// The user clicks what says these words.
fn click(page: &mut Page, words: &str) {
    page.get_by_label(words).click();
    page.step();
    page.step();
}

#[test]
fn with_tabs_one_stands_there_and_the_others_are_not_asked() {
    let mut page = league(page(), vec![beside("tips"), beside("notes")], arranged(Arrange::Tabs));
    assert!(says(&page, "The tips") && says(&page, "The notes"), "both have a tab at once");
    assert!(page.state().is_asked("tips") && !page.state().is_asked("notes"));
    page.state().shows("tips", words("Buy boots"));
    page.step();
    let tops = ["Scoreboard", "The tips", "Buy boots", "End"].map(|own| at(&page, own).top());
    assert!(tops.is_sorted_by(|one, other| one < other), "{tops:?}");

    click(&mut page, "The notes");
    assert!(page.state().is_asked("notes") && !says(&page, "Buy boots"));
    page.state().shows("notes", words("Ward the river"));
    page.step();
    assert!(says(&page, "Ward the river"));
    for _ in 0..LONG {
        page.step();
    }
    assert!(!page.state().is_closed("tips"), "what it knew stays while its place stands");
    click(&mut page, "The tips");
    assert!(says(&page, "Buy boots") && !says(&page, "Ward the river"));
}

#[test]
fn in_an_empty_region_the_others_stand_in_the_middle_of_its_room() {
    let mut page = league(page(), vec![beside("notes")], arranged(Arrange::Tabs));
    page.state().shows("notes", words("Ward the river"));
    let ways = [Arrange::Below, Arrange::Tabs, Arrange::Grid(2)];
    let ways = ways.map(|how| vec![arranged(how)]).into_iter().chain([Vec::new()]);
    for inside in ways {
        let own = with(MATCH, inside.clone());
        page.state().shows("league", column(vec![words("Top"), own, words("End")]));
        page.step();
        let [top, notes, end] = ["Top", "Ward the river", "End"].map(|own| at(&page, own));
        let (before, after) = (notes.top() - top.bottom(), end.top() - notes.bottom());
        assert!(before > 0.0 && (before - after).abs() < 0.5, "{before} {after}: {inside:?}");
    }
}

/// Regression: the pick lay among what the views showed last, which takes nothing more once it is full.
#[test]
fn the_pick_of_a_tab_holds_for_the_next_place_and_after_a_restart() {
    let all = || vec![beside("tips"), beside("notes")];
    let mut first = league(page(), all(), arranged(Arrange::Tabs));
    click(&mut first, "The notes");
    let tabs = first.state().places.tabs().as_ref().clone();
    assert_eq!(tabs, BTreeMap::from([(MATCH.to_owned(), "notes/own".to_owned())]));
    drop(first);
    let again = page();
    again.state().places.set_tabs(tabs);
    let mut page = league(again, all(), arranged(Arrange::Tabs));
    assert!(page.state().is_asked("notes") && !page.state().is_asked("tips"));
    // While that one is away the first stands there; it has its place back when it comes again.
    page.state().places.switch("notes", false);
    page.step();
    page.step();
    assert!(page.state().is_asked("tips") && !says(&page, "The tips"), "one alone has no tab");
    page.state().places.switch("notes", true);
    page.step();
    page.state().shows("notes", words("Ward the river"));
    page.step();
    assert!(says(&page, "Ward the river"));
}

/// As where a layer that is picked in the picture opens its tab.
#[test]
fn the_add_on_opens_a_tab_and_hears_which_one_the_user_picks() {
    let opens = |whose: &str| {
        let open = Some(whose.to_owned()).filter(|own| !own.is_empty());
        let how = Arranged { how: Arrange::Tabs, open, ..Arranged::default() };
        on(said(how, Vec::new()), On::Change, 9)
    };
    let others = vec![beside("tips"), beside("notes"), beside("rank")];
    let mut page = league(page(), others, opens(""));
    assert!(page.state().is_asked("tips") && !page.state().is_asked("notes"), "the first one");
    shows(&mut page, opens("notes/own"));
    page.step();
    assert!(page.state().is_asked("notes"), "the add-on opened it");
    page.state().shows("notes", words("Ward the river"));
    page.step();
    assert!(says(&page, "Ward the river"));

    click(&mut page, "The rank");
    assert_eq!(page.state().texts(), ["rank/own"], "it hears whose it is");
    page.state().shows("rank", words("Gold"));
    page.step();
    assert!(says(&page, "Gold"), "at once, before the add-on follows");
    shows(&mut page, opens("rank/own"));
    page.step();
    assert!(says(&page, "Gold"), "it follows");
    shows(&mut page, opens("notes/own"));
    page.step();
    assert!(says(&page, "Ward the river"), "and opens another one");
    shows(&mut page, opens("nobody/own"));
    page.step();
    assert!(says(&page, "Gold"), "the user's last one, where nobody is called so");
}

#[test]
fn a_tab_is_there_for_whoever_says_so_and_for_nobody_that_crashed() {
    let others = vec![beside("tips"), beside("rank"), that_says("notes")];
    let mut page = league(page(), others, arranged(Arrange::Tabs));
    assert!(says(&page, "The tips") && !says(&page, "The notes"), "it has not said it yet");
    assert!(!page.state().is_asked("notes"), "nor is it asked for the whole");
    page.state().is_there("notes", true);
    page.step();
    assert!(says(&page, "The notes"));
    page.state().is_there("notes", false);
    page.step();
    assert!(!says(&page, "The notes"));
    page.state().is_now("rank", &Condition::Stopped("crashed".to_owned()));
    page.step();
    assert!(!says(&page, "The rank") && !says(&page, "The tips"), "one alone has no tab");
}

#[test]
fn a_tab_whose_part_has_nothing_to_say_says_so_and_stays() {
    let mut page = league(page(), vec![beside("tips"), beside("notes")], arranged(Arrange::Tabs));
    page.state().shows("tips", words("Buy boots"));
    page.step();
    click(&mut page, "The notes");
    page.state().answers("notes", &Content::Nothing);
    page.step();
    assert!(says(&page, "Nothing here") && says(&page, "The notes"));
}

#[test]
fn a_key_of_somebody_behind_a_tab_does_nothing() {
    let with_key = |label: &str, action: u32| {
        let mut own = words(label);
        let (label, key) = (label.to_owned(), "F7".to_owned());
        own.look.menu =
            vec![MenuEntry { label, key, action: Some(action), ..MenuEntry::default() }];
        own
    };
    let press = |page: &mut Page| {
        let before = page.state().acts().len();
        for pressed in [true, false] {
            let (key, modifiers) = (Key::F7, Modifiers::NONE);
            let own = Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            page.event(own);
        }
        page.step();
        page.state().acts().split_off(before)
    };
    // Instead of the player, whose keys are the page's.
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER)]);
    page.state_mut().own.parts =
        ["tips", "notes"].map(|id| Rc::new(who(id, Stands::Beside, PLAYER).added())).to_vec();
    let coach = who("coach", Stands::Instead, PLAYER);
    page.state().there_are(vec![coach, beside("tips"), beside("notes")]);
    let tabs = node(Kind::Added, vec![arranged(Arrange::Tabs)]);
    page.state().shows("coach", tabs);
    page.step();
    page.state().shows("tips", with_key("Boots", 1));
    page.step();
    assert_eq!(press(&mut page), [1]);
    click(&mut page, "The notes");
    page.state().shows("notes", with_key("River", 2));
    page.step();
    assert_eq!(press(&mut page), [2], "the other one is not on the screen");
}

#[test]
fn a_fold_asks_when_it_is_opened() {
    let mut page = league(page(), vec![beside("tips"), beside("notes")], arranged(Arrange::Fold));
    assert!(says(&page, "The tips") && says(&page, "The notes"));
    assert!(!page.state().is_asked("tips") && !page.state().is_asked("notes"));
    let below = at(&page, "The notes").top();
    click(&mut page, "The tips");
    assert!(page.state().is_asked("tips") && !page.state().is_asked("notes"));
    page.state().shows("tips", column(vec![words("Buy boots"), words("And a ward")]));
    page.step();
    assert!(says(&page, "Buy boots") && at(&page, "The notes").top() > below);
    click(&mut page, "The tips");
    assert!(!says(&page, "Buy boots"));
    for _ in 0..LONG {
        page.step();
    }
    assert!(!page.state().is_closed("tips"), "it keeps what it knew");
}

#[test]
fn columns_stand_beside_each_other_and_a_title_over_each() {
    let how = Arranged { how: Arrange::Grid(2), is_titled: true, ..Arranged::default() };
    let others = vec![beside("tips"), beside("notes"), beside("rank")];
    let mut page = league(page(), others, said(how, Vec::new()));
    page.state().shows("tips", words("Buy boots"));
    page.state().shows("notes", words("Ward the river"));
    page.state().shows("rank", words("Gold"));
    page.step();
    let [boots, river, gold] = ["Buy boots", "Ward the river", "Gold"].map(|own| at(&page, own));
    assert_eq!(boots.top(), river.top());
    assert!(boots.right() < river.left() && gold.top() > boots.bottom());
    assert!(at(&page, "The notes").bottom() <= river.top());
    page.state().answers("notes", &Content::Nothing);
    page.step();
    assert!(!says(&page, "The notes"), "its title goes with it");
    assert_eq!(at(&page, "Gold").top(), at(&page, "Buy boots").top(), "and the next one moves up");
}

#[test]
fn a_tree_of_the_add_ons_own_holds_those_that_are_there_and_loses_nobody() {
    let one = |title: &str, name: &str| column(vec![words(title), guest(name)]);
    let tree = column(vec![one("For notes", "notes/own"), one("For tips", "tips/own")]);
    let known = ["tips/own", "notes/own", "rank/own"];
    let others = vec![beside("tips"), beside("notes"), beside("rank"), beside("new")];
    let mut page = league(page(), others, own_tree(&known, tree));
    page.state().shows("tips", words("Buy boots"));
    page.state().answers("notes", &Content::Nothing);
    page.state().shows("rank", words("Gold"));
    page.state().shows("new", words("Just installed"));
    page.step();
    assert!(says(&page, "For tips") && says(&page, "Buy boots"));
    assert!(!says(&page, "For notes"), "what stands around somebody alone goes with them");
    let (boots, new) = (at(&page, "Buy boots"), at(&page, "Just installed"));
    assert!(new.top() >= boots.bottom(), "whom the tree was not made for stands below it");
    assert!(!says(&page, "Gold"), "whom it knows and leaves out does not stand there");
    page.get_by_label("More").click();
    page.run();
    page.get_by_label("The rank").click();
    page.run();
    assert!(says(&page, "Gold"), "but is found");
}

#[test]
fn one_too_large_in_an_arrangement_has_a_line_and_takes_no_room_from_the_others() {
    let how = arranged(Arrange::Below);
    let mut page = league(page(), vec![beside("tips"), beside("flood"), beside("wave")], how);
    let many = || column((0..limits::NESTED / 2 + 2).map(|_| words("again")).collect());
    page.state().shows("tips", words("Buy boots"));
    page.state().shows("flood", many());
    page.state().shows("wave", many());
    page.step();
    assert!(says(&page, "Buy boots"));
    assert!(says(&page, &limits::words(&Refused::Large, "wave")));
}

/// The coach shows the player its own way, with everybody else's in tabs beside the app's own.
fn in_tabs() -> Page {
    let coach = || who("coach", Stands::Instead, PLAYER);
    let mut page = page_with(vec![coach()]);
    let tags = who("tags", Stands::Beside, "elsewhere/place");
    page.state_mut().own.parts = vec![Rc::new(tags.added())];
    page.state().there_are(vec![coach(), tags]);
    let parts = vec![titled("Clip", original()), arranged(Arrange::Tabs)];
    page.state().shows("coach", column(vec![words("Coach"), node(Kind::Added, parts)]));
    page.step();
    page.step();
    page
}

#[test]
fn what_replaces_an_area_has_the_older_parts_among_its_own() {
    let mut page = in_tabs();
    assert!(says(&page, "Clip") && says(&page, "The tags"));
    let own = page.state().drew(PLAYER).expect("its own part goes first");
    assert!(own.top() >= at(&page, "Clip").bottom());
    assert!(own.bottom() <= page.state().room.bottom() + 0.5, "it takes the room below the tabs");
    assert!(page.state().own.is_bare, "the app draws its own without what has a tab now");
    assert!(!page.state().is_asked("tags"));

    click(&mut page, "The tags");
    page.state().shows("tags", words("Ace"));
    page.step();
    assert!(says(&page, "Ace") && page.state().drew(PLAYER).is_none());
    assert!(says(&page, "Coach") && !says(&page, "More"), "nobody is left out");
    page.state().is_now("coach", &Condition::Stopped("crashed".to_owned()));
    page.step();
    assert!(page.state().drew(PLAYER).is_some() && !page.state().own.is_bare);
}

#[test]
fn a_replacement_of_nothing_but_the_others_is_there_while_one_of_them_is() {
    let coach = || who("coach", Stands::Instead, PLAYER);
    let mut page = page_with(vec![coach()]);
    let tags = who("tags", Stands::Beside, "elsewhere/place");
    page.state_mut().own.parts = vec![Rc::new(tags.added())];
    page.state().there_are(vec![coach(), tags]);
    page.state().shows("coach", node(Kind::Added, Vec::new()));
    page.step();
    assert!(page.state().drew(PLAYER).is_some(), "nobody has said anything yet");
    page.state().shows("tags", words("Ace"));
    page.step();
    assert!(says(&page, "Ace") && page.state().drew(PLAYER).is_none());
    page.state().answers("tags", &Content::Nothing);
    page.step();
    assert!(page.state().drew(PLAYER).is_some(), "a blank player");
}

#[test]
fn a_tree_of_its_own_can_put_what_was_there_among_the_others() {
    let mut page = in_tabs();
    let tree = node(Kind::Row, vec![guest("tags/own"), guest("#0")]);
    let parts = vec![original(), own_tree(&["#0", "tags/own"], tree)];
    page.state().shows("coach", node(Kind::Added, parts));
    page.step();
    page.state().shows("tags", button("Ace", 4));
    page.step();
    let own = page.state().drew(PLAYER).expect("it is one of the parts");
    assert!(at(&page, "Ace").right() <= own.left(), "in the order the add-on says");
    click(&mut page, "Ace");
    assert_eq!(page.state().acts(), [4], "it hears its own clicks");
}

/// Two whose titles read the same say whose they are.
#[test]
fn two_of_one_name_say_whose_they_are() {
    let others = vec![beside("tips").called("Notes"), beside("pen").called("Notes")];
    let page = league(page(), others, arranged(Arrange::Tabs));
    assert!(says(&page, "Notes \u{b7} tips") && says(&page, "Notes \u{b7} pen"));
}

#[test]
fn without_a_word_they_stand_below_each_other_as_before() {
    let mut page = league(page(), vec![beside("tips"), beside("notes")], Node::default());
    page.state().shows("tips", words("Buy boots"));
    page.state().shows("notes", words("Ward the river"));
    page.step();
    let all = ["Scoreboard", "Buy boots", "Ward the river", "End"];
    let tops = all.map(|own| at(&page, own).top());
    assert!(tops.is_sorted_by(|one, other| one < other), "{tops:?}");
    assert!(!says(&page, "The tips"));
}
