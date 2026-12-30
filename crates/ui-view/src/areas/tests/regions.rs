//! The same for a region an add-on opens in its own view.

use backspin_contract::Blob;
use backspin_contract::link::Condition;
use backspin_contract::place::Stands;
use backspin_contract::view::{Kind, Node};
use egui_kittest::kittest::Queryable;

use super::town::{Page, at, button, column, original, owner, page, region, says, who, words};
use crate::tests::bench::node;

const MATCH: &str = "league/match";
const BELOW: &str = "league/match/below";

/// A region of the league with what stands there by itself.
fn with(name: &str, inside: Vec<Node>) -> Node {
    node(Kind::Region { name: name.to_owned(), subject: Blob::default() }, inside)
}

/// The page of the league with a match on it, and `others` in its regions.
fn league(others: Vec<super::town::Who>) -> Page {
    let mut page = page();
    let league = owner("league", &["league/match", "league/match/below"]);
    page.state_mut().page = Some(league.added());
    let ids: Vec<_> = others.iter().map(|own| own.id).collect();
    page.state().there_are(std::iter::once(league).chain(others).collect());
    page.step();
    for id in ids {
        page.state().places.switch(id, true);
    }
    page.step();
    let below = with(BELOW, vec![words("Runes")]);
    let scoreboard = with(MATCH, vec![button("Scoreboard", 1), below]);
    page.state().shows("league", column(vec![words("Match"), scoreboard, words("End")]));
    page.step();
    page
}

#[test]
fn what_stands_there_by_itself_is_drawn_until_somebody_replaces_it() {
    let mut page = league(vec![who("bracket", Stands::Instead, MATCH)]);
    assert!(says(&page, "Scoreboard") && says(&page, "Runes"), "the other one is slow");
    let end = at(&page, "End");
    page.state().shows("bracket", column(vec![words("Bracket"), region(BELOW)]));
    page.step();
    assert!(says(&page, "Bracket") && !says(&page, "Scoreboard"));
    assert!(says(&page, "Runes"), "the part of it stands in the other view");
    assert!(at(&page, "End").top() < end.top(), "the page is as high as what is there");
    page.state().is_now("bracket", &Condition::Stopped("crashed".to_owned()));
    page.step();
    assert!(says(&page, "Scoreboard") && !says(&page, "Bracket"));
}

#[test]
fn around_it_the_owners_own_works_as_before() {
    let mut page = league(vec![
        who("frame", Stands::Around, MATCH),
        who("tips", Stands::Beside, MATCH),
        who("notes", Stands::Beside, BELOW),
    ]);
    page.state().shows("frame", column(vec![words("Head"), original(), words("Foot")]));
    page.state().shows("tips", words("Tips"));
    page.state().shows("notes", words("Notes"));
    page.step();
    let tops = ["Match", "Head", "Scoreboard", "Runes", "Notes", "Tips", "Foot", "End"];
    let tops = tops.map(|words| at(&page, words).top());
    assert!(tops.is_sorted(), "{tops:?}");
    page.get_by_label("Scoreboard").click();
    page.step();
    assert_eq!(page.state().acts(), [1], "its owner hears the click");
}

#[test]
fn nobody_stands_in_themselves() {
    let mut page = league(vec![who("loop", Stands::Instead, MATCH)]);
    page.state().shows("loop", column(vec![words("Loop"), region(MATCH)]));
    page.step();
    assert!(says(&page, "Loop") && !says(&page, "Scoreboard"));
}
