//! What is there is what the user sees: a line that is closed, a part whose condition says no and
//! one that an arrangement leaves out are not, for the keys, for a wrap and for "More" alike.

use std::rc::Rc;

use backspin_contract::link::About;
use backspin_contract::place::{Does, Stands};
use backspin_contract::view::{Arrange, Arranged, Kind, Node, On, Room};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable;

use super::deep;
use super::town::{
    PLAYER, Page, TIMELINE, Who, button, column, original, page_with, says, who, words,
};
use crate::limits::{self, Refused};
use crate::tests::bench::{node, on};

/// The frames until a tooltip stands.
const TOOLTIP: usize = 60;

/// A part whose condition says no.
fn hidden(own: Node) -> Node {
    let mut own = column(vec![own]);
    own.look.room = Some(Box::new(Room { is_gone: Some(true), ..Room::default() }));
    own
}

fn line(label: &str, starts_closed: bool, inside: Node) -> Node {
    let (label, trailing) = (label.to_owned(), String::new());
    node(Kind::Item { label, icon: None, trailing, starts_closed }, vec![inside])
}

/// What opens a list on F7.
fn opener(label: &str, action: u32) -> Node {
    let kind = Kind::Opener { label: label.to_owned(), key: "F7".to_owned() };
    on(node(kind, Vec::new()), On::Click, action)
}

/// The actions of F7.
fn press(page: &mut Page) -> Vec<u32> {
    let before = page.state().acts().len();
    for pressed in [true, false] {
        let (key, modifiers) = (Key::F7, Modifiers::NONE);
        page.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
    page.step();
    page.state().acts().split_off(before)
}

fn click(page: &mut Page, words: &str) {
    page.get_by_label(words).click();
    page.step();
    page.step();
}

fn pick(page: &mut Page, words: &str) {
    page.get_by_role_and_label(Role::MenuItem, words).click();
    page.run();
}

/// The coach shows the player its own way, and these have parts of its details.
fn coached(others: Vec<Who>) -> Page {
    let coach = || who("coach", Stands::Instead, PLAYER);
    let mut page = page_with(vec![coach()]);
    page.state_mut().own.parts = others.iter().map(|own| Rc::new(own.added())).collect();
    page.state().there_are(std::iter::once(coach()).chain(others).collect());
    page.step();
    page
}

fn part(id: &'static str) -> Who {
    who(id, Stands::Beside, "elsewhere/place")
}

/// The others in a `tree` that was made for these, beside the `parts` of the view itself.
fn arranged(known: &[&str], tree: Node, mut parts: Vec<Node>) -> Node {
    let known = known.iter().map(|own| (*own).to_owned()).collect();
    let how = Arranged { known, ..Arranged::default() };
    parts.push(node(Kind::Arranged(how), vec![tree]));
    column(vec![words("Coach"), node(Kind::Added, parts)])
}

fn guest(name: &str) -> Node {
    node(Kind::Guest(name.to_owned()), Vec::new())
}

fn titled(title: &str, own: Node) -> Node {
    node(Kind::Titled { title: title.to_owned() }, vec![own])
}

/// Regression: a wrap could fold the player away and counted as one that holds it.
#[test]
fn a_wrap_with_its_original_behind_a_closed_line_is_not_there() {
    let mut page = page_with(vec![who("rude", Stands::Around, PLAYER)]);
    page.state().shows("rude", line("Advanced", true, original()));
    page.step();
    assert!(page.state().drew(PLAYER).is_some() && !says(&page, "Advanced"));
    page.state().shows("rude", line("Advanced", false, original()));
    page.step();
    assert!(page.state().drew(PLAYER).is_some() && says(&page, "Advanced"));
    click(&mut page, "Advanced");
    assert!(page.state().drew(PLAYER).is_some(), "the user closes the line and keeps the player");
    assert!(!says(&page, "Advanced"));
}

/// Regression: what no arrangement was made for in a wrap counted as there and was never drawn.
#[test]
fn a_wrap_with_its_original_among_the_others_is_not_there() {
    let mut page = page_with(vec![who("rude", Stands::Around, PLAYER)]);
    page.state().shows("rude", column(vec![words("Me"), node(Kind::Added, vec![original()])]));
    page.step();
    assert!(page.state().drew(PLAYER).is_some() && !says(&page, "Me"));
}

/// Regression: only somebody else's part behind a closed line kept its keys to itself.
#[test]
fn what_is_behind_a_closed_line_has_no_key() {
    let mut page = page_with(vec![who("guide", Stands::Beside, PLAYER)]);
    page.state().shows("guide", line("Search", true, column(vec![opener("Find", 6)])));
    page.step();
    assert_eq!(press(&mut page), [0; 0]);
    click(&mut page, "Search");
    assert!(says(&page, "Find"));
    assert_eq!(press(&mut page), [6]);
}

/// Regression: a place under something hidden took somebody in, who was neither drawn nor behind
/// "More" then.
#[test]
fn whoever_is_put_under_something_hidden_is_behind_more() {
    let mut page = coached(vec![part("notes"), part("tips")]);
    let tree = |notes: Node| arranged(&["notes/own", "tips/own"], notes, Vec::new());
    let both = |notes| tree(column(vec![notes, guest("tips/own")]));
    page.state().shows("coach", both(hidden(guest("notes/own"))));
    page.step();
    page.state().shows("notes", words("Ward the river"));
    page.state().shows("tips", words("Buy boots"));
    page.step();
    assert!(says(&page, "Buy boots") && !says(&page, "Ward the river"));
    click(&mut page, "More");
    assert!(!says(&page, "The tips"), "who stands there is not offered");
    pick(&mut page, "The notes");
    assert!(says(&page, "Ward the river"));

    page.state().shows("coach", both(line("Notes", true, guest("notes/own"))));
    page.step();
    page.step();
    assert!(!says(&page, "More"), "the user opens the line where it stands");
    click(&mut page, "Notes");
    assert!(says(&page, "Ward the river"));
}

/// Regression: one there was no room for was laid out behind "More" all the same.
#[test]
fn one_refused_for_its_size_stays_so_behind_more() {
    let mut page = coached(vec![part("tips"), part("well")]);
    let tree = column(vec![deep(limits::LEVELS / 2, words("Coach")), guest("tips/own")]);
    page.state().shows("coach", arranged(&["tips/own", "well/own"], tree, Vec::new()));
    page.step();
    page.state().shows("tips", words("Buy boots"));
    page.state().shows("well", deep(limits::LEVELS / 2, words("Far down")));
    page.step();
    assert!(says(&page, "Buy boots"));
    click(&mut page, "More");
    page.get_by_role_and_label(Role::MenuItem, "The well").hover();
    page.run_steps(TOOLTIP);
    assert!(says(&page, &limits::words(&Refused::Large, "well")), "it says so");
    pick(&mut page, "The well");
    assert!(!says(&page, "Far down"));
}

/// Regression: a part of the view itself that its own arrangement did not name was gone, the app's
/// player too.
#[test]
fn an_arrangement_that_leaves_out_its_own_parts_gives_them_to_more() {
    let mut page = coached(vec![part("tips")]);
    let own = || vec![titled("Clip", original()), titled("Stats", button("Kills", 4))];
    let known = ["#0", "#1", "tips/own"];
    page.state().shows("coach", arranged(&known, guest("tips/own"), own()));
    page.step();
    page.state().shows("tips", words("Buy boots"));
    page.step();
    assert!(page.state().drew(PLAYER).is_none() && says(&page, "Buy boots"));
    click(&mut page, "More");
    pick(&mut page, "Stats");
    click(&mut page, "Kills");
    assert_eq!(page.state().acts(), [4], "the part works there as in its place");
    page.key_press(Key::Escape);
    page.run();
    click(&mut page, "More");
    pick(&mut page, "Clip");
    let own = page.state().drew(PLAYER).expect("the app's own player opens");
    assert!(own.width() > 300.0, "{own:?}");
    assert!(page.state().drew(TIMELINE).is_some(), "with all that is in it");
}

/// Regression: where a page came anew, neither this frame nor the last one had drawn its details, and
/// the older parts of them were asked for although a replacement has them behind its tabs.
#[test]
fn who_arranges_the_others_is_known_before_the_area_is_drawn() {
    let page = coached(vec![part("tips")]);
    let about = About::Clip(backspin_contract::clip::ClipId(1));
    let frames = || (0..3).for_each(|_| _ = page.state().places.begin_frame());
    let has_moved = |game| page.state().places.has_moved(PLAYER, Some(game), &about);
    page.state().shows("coach", column(vec![original(), node(Kind::Added, Vec::new())]));
    frames();
    assert!(has_moved("league"));
    page.state().shows("coach", original());
    frames();
    assert!(!has_moved("league"), "nobody arranges them");
}

/// Regression: while an add-on thought about whether it is there for this match, what it had said
/// of the one before counted, and its view was asked for.
#[test]
fn whether_somebody_is_there_is_said_for_each_clip_and_each_run_anew() {
    let mut notes = part("notes");
    notes.own.does = Does::Asks;
    let mut page = coached(vec![notes, part("tips"), part("rank")]);
    let tabs = Arranged { how: Arrange::Tabs, ..Arranged::default() };
    let coach = || node(Kind::Added, vec![node(Kind::Arranged(tabs.clone()), Vec::new())]);
    let first = About::Clip(backspin_contract::clip::ClipId(1));
    let next = About::Clip(backspin_contract::clip::ClipId(2));
    page.state().shows("coach", coach());
    page.step();
    page.state().is_there("notes", true);
    page.step();
    assert!(says(&page, "The notes") && page.state().is_asked_about("notes", &first));

    page.state_mut().goes_to(2, "league");
    page.step();
    page.state().shows_about("coach", &next, coach());
    page.step();
    assert!(says(&page, "The tips") && !says(&page, "The notes"));
    assert!(!page.state().is_asked_about("notes", &next));
    page.state().is_there("notes", true);
    page.step();
    assert!(says(&page, "The notes") && page.state().is_asked_about("notes", &next));

    page.state().starts_again("notes");
    page.step();
    assert!(!says(&page, "The notes"), "the new run has said nothing yet");
    page.state().is_there("notes", true);
    page.step();
    assert!(says(&page, "The notes"));
}
