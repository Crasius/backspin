//! The same for a region an add-on opens in its own view.

use backspin_contract::Blob;
use backspin_contract::link::{About, Condition};
use backspin_contract::place::Stands;
use backspin_contract::view::Kind;
use egui_kittest::kittest::Queryable;

use super::town::{
    Page, Who, at, button, column, original, owner, page, region, says, who, with, words,
};
use crate::limits::{self, Refused};

const MATCH: &str = "league/match";
const BELOW: &str = "league/match/below";

/// The page of the league with a match on it, and `others` in its regions.
fn league(others: Vec<Who>) -> Page {
    league_of(owner("league", &[MATCH, BELOW]), others)
}

fn league_of(league: Who, others: Vec<Who>) -> Page {
    let mut page = page();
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

/// Two that open a region each stand in the other's: the cups in a match of the league, and the
/// league in the table of the cups, with that match once more. The circle ends where it closes.
#[test]
fn two_that_open_regions_in_each_other_end_in_a_line_that_says_so() {
    const TABLE: &str = "cups/table";
    let own = owner("league", &[MATCH, BELOW]).also(Stands::Beside, TABLE);
    let cups = who("cups", Stands::Beside, MATCH).opens(&[TABLE]);
    let mut page = league_of(own, vec![cups]);
    page.state().shows("cups", column(vec![words("Cups"), with(TABLE, vec![words("Table")])]));
    page.step();
    let again = with(MATCH, vec![words("Again")]);
    page.state().shows("league/also", column(vec![words("Round"), again]));
    page.step();
    assert!(says(&page, "Table") && says(&page, "Round") && says(&page, "Again"));
    assert_eq!(page.query_all_by_label("Cups").count(), 1, "not in the match that is in them");
    let line = limits::words(&Refused::Large, "cups");
    assert!(says(&page, &line), "it says who is not there");
}

/// A match in which somebody stands beside a part of it, shown by another one: they are there once,
/// and the part takes the room it has.
#[test]
fn who_stands_in_a_part_of_a_region_is_there_once_wherever_that_is_put() {
    let mut page =
        league(vec![who("bracket", Stands::Instead, MATCH), who("notes", Stands::Beside, BELOW)]);
    page.state().shows("notes", words("Notes"));
    page.state().shows("bracket", column(vec![words("Bracket"), region(BELOW), words("Foot")]));
    page.step();
    assert_eq!(page.query_all_by_label("Notes").count(), 1);
    let tops = ["Bracket", "Runes", "Notes", "Foot"].map(|words| at(&page, words).top());
    assert!(tops.is_sorted_by(|one, other| one < other), "{tops:?}");
}

/// A region that has room to spare: who stands beside follows right below what is in it.
#[test]
fn who_stands_beside_follows_what_is_there_and_not_the_end_of_the_room() {
    let mut page = page();
    let league = owner("league", &[MATCH]);
    page.state_mut().page = Some(league.added());
    page.state().there_are(vec![league, who("tips", Stands::Beside, MATCH)]);
    page.step();
    let mut own = with(MATCH, vec![words("Scoreboard")]);
    own.look.height = Some(300.0);
    page.state().shows("league", column(vec![own]));
    page.step();
    page.state().shows("tips", words("Tips"));
    page.step();
    let (own, tips) = (at(&page, "Scoreboard"), at(&page, "Tips"));
    assert!(tips.top() >= own.bottom() && tips.top() < own.bottom() + 40.0, "{own:?} {tips:?}");
}

/// The same region for two matches, one of which its guest knows nothing about yet.
#[test]
fn one_match_never_shows_what_was_said_of_another() {
    let mut page = league(vec![who("tips", Stands::Beside, MATCH)]);
    let of = |id: u8| {
        let mut own = with(MATCH, vec![words(&format!("Match {id}"))]);
        if let Kind::Region { subject, .. } = &mut own.kind {
            *subject = Blob(vec![id]);
        }
        own
    };
    page.state().shows("league", column(vec![of(1), of(2)]));
    page.step();
    let about = |id: u8| About::Own(Blob(vec![id]));
    page.state().shows_about("tips", &about(1), words("Tips of the first"));
    page.step();
    page.step();
    assert_eq!(page.query_all_by_label("Tips of the first").count(), 1);
}
