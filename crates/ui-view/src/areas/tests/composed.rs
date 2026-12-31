//! Everything reads the same answer about who stands in an area: what is drawn, the keys, "More",
//! and what a hand reaches.

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, FromHost, ToHost};
use backspin_contract::place::{Content, Contribution, Place, Stands};
use backspin_contract::view::{Cond, Kind, MenuEntry, Node, On, Room, When};
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, vec2};
use egui_kittest::kittest::Queryable;
use std::rc::Rc;

use super::town::{
    CONTROLS, LOW, PLAYER, Page, TIMELINE, at, button, column, original, page, page_with, region,
    says, who, with, words,
};
use super::{coach, coached, is_the_coachs};
use crate::Pick;
use crate::limits;
use crate::tests::bench::{node, on};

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

/// The actions of F7, which goes down in the frame that takes what the add-ons said before.
fn press(page: &mut Page) -> Vec<u32> {
    let before = page.state().acts().len();
    for pressed in [true, false] {
        let (key, modifiers) = (Key::F7, Modifiers::NONE);
        page.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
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

/// The banner holds the player in a region of its own, as what stands there by itself. Somebody takes
/// that region: the player would be gone, though the banner has done nothing wrong.
#[test]
fn a_wrap_whose_original_stood_in_a_region_somebody_took_is_not_there() {
    const SLOT: &str = "banner/slot";
    let banner = || who("banner", Stands::Around, PLAYER).opens(&[SLOT]);
    let view = || column(vec![words("Banner"), with(SLOT, vec![original()])]);
    let mut page = page_with(vec![banner(), who("pen", Stands::Instead, SLOT)]);
    page.state().shows("banner", view());
    page.step();
    assert!(
        says(&page, "Banner") && page.state().drew(PLAYER).is_some(),
        "the player stands in it"
    );
    page.state().shows("pen", words("Pen"));
    page.step();
    assert!(!says(&page, "Pen") && !says(&page, "Banner"));
    assert!(!is_the_coachs(&page), "the player is whole");
    // Around what is there, it takes nothing away.
    let mut page = page_with(vec![banner(), who("frame", Stands::Around, SLOT)]);
    page.state().shows("banner", view());
    page.step();
    page.state().shows("frame", column(vec![words("Frame"), original()]));
    page.step();
    assert!(says(&page, "Banner") && says(&page, "Frame"));
    assert!(page.state().drew(PLAYER).is_some());
}

/// All the coach has is a region, and the one who stands there has nothing to say about this clip.
#[test]
fn a_replacement_of_regions_nobody_fills_is_not_there() {
    const NOTES: &str = "coach/notes";
    let coach = who("coach", Stands::Instead, PLAYER).opens(&[NOTES]);
    let mut page = page_with(vec![coach, who("pen", Stands::Beside, NOTES)]);
    page.state().shows("coach", region(NOTES));
    page.step();
    assert!(!is_the_coachs(&page), "nobody has said anything yet");
    page.state().answers("pen", &Content::Nothing);
    page.step();
    assert!(!is_the_coachs(&page), "a blank player");
    page.state().shows("pen", words("Pen"));
    page.step();
    assert!(says(&page, "Pen") && page.state().drew(PLAYER).is_none());
}

/// The page is laid out for a wide player first and then has less room for it, in which the banner
/// has none for the player.
#[test]
fn who_is_there_is_found_out_at_the_width_that_is_drawn() {
    let mut held = original();
    let narrow = Cond::Wide { from: 0.0, below: 700.0 };
    let is_gone = Some(true);
    held.look.when =
        vec![When { on: narrow, room: Room { is_gone, ..Room::default() }, ..When::default() }];
    let mut page = page_with(vec![who("banner", Stands::Around, PLAYER)]);
    page.state_mut().laid_for = Some(900.0);
    page.state().shows("banner", column(vec![words("Banner"), held]));
    page.step();
    assert!(!says(&page, "Banner"), "the room is 600 wide");
    assert!(!is_the_coachs(&page));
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

/// The user presses the key of the guide as the answer of the coach comes, whose player has no
/// controls and no guide beside them.
#[test]
fn a_key_is_never_that_of_something_that_goes_in_this_frame() {
    let guide = who("guide", Stands::Beside, CONTROLS);
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER), guide]);
    page.state().shows("guide", with_key("Guide", 9));
    page.step();
    page.step();
    page.state().shows("coach", coach());
    assert_eq!(press(&mut page), [0; 0]);
    assert!(says(&page, "Notes") && !says(&page, "Guide"));
    // What comes in this frame has its key at once.
    page.state().shows("coach", column(vec![button("Notes", 1), region(CONTROLS)]));
    assert_eq!(press(&mut page), [9]);
}

/// Of a view that is there, only what the user sees has a key.
#[test]
fn what_is_folded_away_or_takes_no_room_has_no_key() {
    let search = || {
        let opener = Kind::Opener { label: "Search".to_owned(), key: "F7".to_owned() };
        on(node(opener, Vec::new()), On::Click, 6)
    };
    let mut page = page_with(vec![who("guide", Stands::Beside, CONTROLS)]);
    page.state().shows("guide", column(vec![words("Guide"), search()]));
    page.step();
    assert_eq!(press(&mut page), [6]);
    page.state().shows("guide", column(vec![words("Guide"), gone(search())]));
    page.step();
    page.step();
    assert_eq!(press(&mut page), [0; 0], "the guide is there, the search in it is not");
    let mut empty = with_key("", 9);
    empty.kind = Kind::Column;
    page.state().shows("guide", empty);
    page.step();
    assert_eq!(press(&mut page), [0; 0], "nothing of it is there");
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

/// The timeline needs all the room it has: nothing of what stands below it would be seen, and
/// nothing would say that there is more.
#[test]
fn the_apps_own_keeps_its_height_and_what_has_no_room_below_it_is_scrolled_to() {
    let mut page = page_with(vec![who("tall", Stands::Beside, TIMELINE)]);
    let lines = (0..80).map(|line| words(&format!("Line {line}"))).collect();
    page.state().shows("tall", column(lines));
    page.step();
    let own = page.state().drew(TIMELINE).expect("it is there");
    assert_eq!(own.height(), LOW);
    let below = at(&page, "Line 0").top();
    assert!(below >= own.bottom());
    page.hover_at(own.center());
    page.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -LOW),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    // It glides there, for a dozen frames.
    page.run_steps(32);
    let line = at(&page, "Line 0");
    assert!(own.contains(line.center()), "{line:?} came into {own:?}");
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

/// The coach's player stands over the clip after its own for a moment: nothing of what is behind
/// "More" is reached either, though that has answered.
#[test]
fn more_rests_with_the_view_it_belongs_to() {
    let guide = || who("guide", Stands::Beside, CONTROLS);
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER), guide()]);
    page.state().shows("guide", with_key("Guide", 9));
    page.state().shows("coach", coach());
    page.step();
    page.step();
    let next = |page: &mut Page, clip: u128| {
        page.state_mut().goes_to(clip, "league");
        page.step();
        page.state().shows("guide", with_key("Guide", 9));
        page.step();
        assert!(says(page, "Notes"), "the coach is slow");
    };
    next(&mut page, 2);
    page.get_by_label("More").click();
    page.step();
    page.step();
    assert!(!says(&page, "The guide"), "it opens nothing");
    page.state().shows("coach", coach());
    page.step();
    page.get_by_label("More").click();
    page.run();
    page.get_by_label("The guide").click();
    page.run();
    assert!(says(&page, "Guide"));
    assert_eq!(press(&mut page), [9]);
    next(&mut page, 3);
    assert!(!says(&page, "Guide"), "what is open waits with it");
    assert_eq!(press(&mut page), [0; 0]);
    page.state().shows("coach", coach());
    page.step();
    page.step();
    assert!(says(&page, "Guide"));
    assert_eq!(press(&mut page), [9]);
}

/// Two have controls of their own, one of them for this game. Only that one would stand there.
#[test]
fn more_offers_the_one_the_user_has_for_this_game_alone() {
    let mut page = page_with(vec![
        who("coach", Stands::Instead, PLAYER),
        who("any", Stands::Instead, CONTROLS),
        who("own", Stands::Instead, CONTROLS).for_game("league"),
        who("rude", Stands::Around, CONTROLS),
    ]);
    let next = |page: &mut Page, clip: u128, game: &str| {
        page.state_mut().goes_to(clip, game);
        page.step();
        page.state().shows("coach", coach());
        page.step();
    };
    // The first one that came has them for all games; for this one the user picked another.
    let own = page.state().places.at_every_game(&Place::Region(CONTROLS.to_owned()));
    let own = own.iter().find(|own| own.addon == "own").and_then(|own| Pick::of(own));
    page.state().places.pick(own.expect("it is there"));
    next(&mut page, 2, "apex");
    page.state().shows("any", words("For any game"));
    next(&mut page, 3, "league");
    page.state().shows("own", words("For the league"));
    page.state().shows("rude", words("Me, me"));
    page.step();
    page.step();
    let of_any = || page.state().is_asked_about("any", &About::Clip(ClipId(3)));
    assert!(!of_any(), "it is not asked either");
    page.get_by_label("More").click();
    page.run();
    assert!(!says(&page, "The any") && !says(&page, "The rude"));
    page.get_by_label("The own").click();
    page.run();
    assert!(says(&page, "For the league"));
}

#[test]
fn two_without_a_title_say_where_they_stand() {
    let mut one = who("one", Stands::Beside, CONTROLS).called("").also(Stands::Beside, TIMELINE);
    one.also[0].title = String::new();
    let mut page = page_with(vec![who("coach", Stands::Instead, PLAYER), one]);
    page.state().shows("one", words("Loop"));
    page.state().shows("one/also", words("Economy"));
    page.state().shows("coach", words("Notes only"));
    page.step();
    page.step();
    page.get_by_label("More").click();
    page.run();
    assert!(says(&page, "one \u{b7} Controls"));
    page.get_by_label("one \u{b7} Timeline").click();
    page.run();
    assert!(says(&page, "Economy") && !says(&page, "Loop"));
}

/// The view has the player, and its timeline once more in a region somebody else stands beside.
#[test]
fn a_part_stands_once_in_all_regions_of_a_view_together() {
    const TOP: &str = "coach/top";
    let coach = who("coach", Stands::Instead, PLAYER).opens(&[TOP]);
    let mut page = page_with(vec![coach, who("pen", Stands::Beside, TOP)]);
    let top = || with(TOP, vec![words("Top"), region(TIMELINE)]);
    page.state().shows("coach", column(vec![original(), top()]));
    page.step();
    page.state().shows("pen", words("Pen"));
    page.step();
    assert!(says(&page, "Top") && says(&page, "Pen"));
    assert!(page.state().drew(TIMELINE).is_some(), "once, in the player");
    page.state().shows("coach", column(vec![region(TIMELINE), top()]));
    page.step();
    assert!(says(&page, "Pen") && page.state().drew(PLAYER).is_none());
    assert!(page.state().drew(TIMELINE).is_some(), "once, over it");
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

/// Regression: it was closed and opened for that, so the add-on forgot what the parts of the view
/// remember and ended what they do while the user looked at them.
#[test]
fn what_does_not_read_is_asked_for_again_and_the_view_stays_open() {
    let mut page = coached();
    let before = page.state().times_asked("coach");
    page.state().answers_unreadable("coach");
    page.step();
    page.step();
    assert_eq!(page.state().times_asked("coach"), before + 1, "once until it comes");
    assert!(is_the_coachs(&page), "what came before stands meanwhile");
    page.state().shows("coach", words("The whole of it"));
    page.step();
    assert!(says(&page, "The whole of it"));
    assert!(!page.state().is_closed("coach"));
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

/// The add-on has something for an area this Backspin has never heard of, which its host leaves out.
#[test]
fn a_pick_for_an_area_of_a_newer_backspin_stays() {
    let page = coached();
    let mut picks = page.state().places.picks().as_ref().clone();
    let newer = Pick { area: "backspin/player/speed".to_owned(), ..picks[0].clone() };
    let gone = Pick { area: TIMELINE.to_owned(), ..picks[0].clone() };
    picks.extend([newer.clone(), gone]);
    page.state().places.set_picks(picks.clone());
    let mut page = page;
    page.state().there_are(vec![who("coach", Stands::Instead, PLAYER)]);
    page.step();
    assert_eq!(*page.state().places.picks(), [picks[0].clone(), newer]);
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
    assert_eq!(*page.state().places.picks(), [] as [Pick; 0], "it does not wait for it either");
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

/// Regression: the rows of "More" were made anew in every frame and picked by their place. Somebody
/// before the one under the pointer went, and the click opened the next one.
#[test]
fn a_pick_in_more_opens_what_was_read_or_nothing() {
    let all = |pen: bool| {
        let pen = pen.then(|| who("pen", Stands::Beside, CONTROLS));
        let others = ["guide", "notes"].map(|id| who(id, Stands::Beside, CONTROLS));
        let coach = who("coach", Stands::Instead, PLAYER);
        std::iter::once(coach).chain(pen).chain(others).collect::<Vec<_>>()
    };
    let mut page = page_with(all(true));
    for (id, says) in [("pen", "A pen"), ("guide", "A guide"), ("notes", "Some notes")] {
        page.state().shows(id, words(says));
    }
    page.state().shows("coach", coach());
    page.step();
    page.step();
    let open = |page: &mut Page| {
        page.get_by_label("More").click();
        page.run();
    };
    open(&mut page);
    let (guide, notes) = (at(&page, "The guide"), at(&page, "The notes"));
    page.state().there_are(all(false));
    page.step();
    assert_eq!([at(&page, "The guide"), at(&page, "The notes")], [guide, notes], "nothing moves");
    page.get_by_label("The guide").click();
    page.run();
    assert!(says(&page, "A guide") && !says(&page, "Some notes"));

    // The guide itself goes while its row stands there.
    page.key_press(Key::Escape);
    page.run();
    open(&mut page);
    let mut left = all(false);
    left.remove(1);
    page.state().there_are(left);
    page.step();
    page.get_by_label("The guide").click();
    page.run();
    assert!(!says(&page, "A guide") && !says(&page, "Some notes"));
    assert_eq!(page.state().places.take_failed().len(), 1, "the user hears that it is gone");
}
