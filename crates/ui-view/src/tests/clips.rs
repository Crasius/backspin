//! Nodes that are clips to the page they stand on, and the app's own pictures of clips.

use backspin_contract::clip::ClipId;
use backspin_contract::view::{
    Cond, Kind, MenuEntry, Node, On, Paint, PlayerPart, Room, State, TextStyle, Value, Weight, When,
};
use egui::accesskit::Role;
use egui::{PointerButton, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{bench, button, done, drag_and_drop};
use crate::tests::bench::{Bench, node, on, text};

/// A card that is `clip`, with a button in it that the add-on hears.
fn card(clip: u128) -> Node {
    let words = text(TextStyle::Label, &format!("Round {clip}"));
    let own = on(button("Watch", Weight::Normal), On::Click, 7);
    let mut card = node(Kind::Card, vec![words, own]);
    card.look.name = format!("Card {clip}");
    card.look.clip = Some(ClipId(clip));
    card
}

/// A player nobody steers.
fn picture_of(clip: u128) -> Kind {
    Kind::Player { clip: ClipId(clip), key: String::new(), part: PlayerPart::Whole }
}

fn of(harness: &Harness<'_, Bench>, name: &str) -> [Vec<u128>; 3] {
    let _there = harness.get_by_label(name);
    let stage = &harness.state().stage;
    [&stage.opened, &stage.menus, &stage.carried].map(|all| all.iter().map(|own| own.0).collect())
}

#[test]
fn the_page_hears_what_the_user_does_with_a_clip_and_what_is_in_it_keeps_its_own() {
    // What stands around it hears none of it.
    let mut harness = bench(on(node(Kind::Card, vec![card(1)]), On::Click, 9));
    harness.get_by_label("Card 1").click();
    harness.run();
    harness.get_by_label("Card 1").click_secondary();
    harness.run();
    assert_eq!(of(&harness, "Card 1"), [vec![1], vec![1], vec![]]);
    let from = harness.get_by_label("Card 1").rect().center();
    drag_and_drop(&mut harness, from, from + vec2(60.0, 0.0));
    assert_eq!(of(&harness, "Card 1"), [vec![1], vec![1], vec![1]], "a drag is no click");
    assert_eq!(done(&harness), []);

    harness.get_by_label("Watch").click();
    harness.run();
    assert_eq!(done(&harness), [(7, Value::None)]);
    assert_eq!(of(&harness, "Card 1")[0], [1], "the button is the add-on's");
}

/// With hands of the add-on's own on it the core tells apart whom a click is for.
#[test]
fn a_clip_that_looks_another_way_while_it_is_selected_is_one_all_the_same() {
    let hidden = |is_hidden| Paint { is_hidden: Some(is_hidden), ..Paint::default() };
    let on_selected = Cond::Within("card".into(), Box::new(Cond::Is(State::Selected)));
    let mut mark = text(TextStyle::Label, "Picked");
    mark.look.paint = Some(Box::new(hidden(true)));
    mark.look.when = vec![When { on: on_selected, paint: hidden(false), room: Room::default() }];
    let mut own = on(card(1), On::Click, 3);
    own.look.group = "card".into();
    own.children.push(mark);
    let mut harness = bench(on(node(Kind::Card, vec![own]), On::Click, 9));
    assert!(harness.query_by_label("Picked").is_none());
    harness.get_by_label("Card 1").click();
    harness.run();
    assert_eq!(done(&harness), [(3, Value::None)], "what it does itself is done too");
    assert_eq!(of(&harness, "Card 1")[0], [1]);
    harness.state_mut().stage.picked = vec![ClipId(1)];
    harness.run();
    assert!(harness.query_by_label("Picked").is_some());
}

#[test]
fn a_menu_and_a_drag_of_its_own_stand_in_place_of_the_clips() {
    let mut own = card(1);
    own.look.menu = vec![MenuEntry { label: "Take it out".into(), ..MenuEntry::default() }];
    own.look.drags = Some("one".into());
    let mut harness = bench(own);
    let from = harness.get_by_label("Card 1").rect().center();
    drag_and_drop(&mut harness, from, from + vec2(60.0, 0.0));
    harness.get_by_label("Card 1").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Take it out").is_some());
    assert_eq!(of(&harness, "Card 1"), [vec![], vec![], vec![]]);
}

#[test]
fn pictures_of_clips_leave_out_what_is_gone_and_say_which_are_selected() {
    let clips = (1..=4).map(ClipId).collect();
    let mut harness = bench(node(Kind::Clips { clips, in_one_line: false }, Vec::new()));
    harness.state_mut().stage.gone = vec![ClipId(2)];
    harness.state_mut().stage.picked = vec![ClipId(3)];
    harness.run();
    let all = harness.get_all_by_role(Role::Button);
    let all: Vec<_> =
        all.map(|own| (own.accesskit_node().label(), own.accesskit_node().is_selected())).collect();
    let own = |clip: u8, is_selected| (Some(format!("Clip {clip}")), Some(is_selected));
    assert_eq!(all, [own(1, false), own(3, true), own(4, false)]);
    harness.get_by_label("Clip 4").click();
    harness.run();
    harness.get_by_label("Clip 3").click_button(PointerButton::Secondary);
    harness.run();
    assert_eq!(of(&harness, "Clip 1"), [vec![4], vec![3], vec![]]);
}

/// What a range of the selection runs over: every clip as it stands, also past what is seen, and none
/// that is folded, left out or gone.
#[test]
fn the_page_is_told_how_the_clips_stand() {
    let folded = Kind::Item {
        label: "Older".into(),
        icon: None,
        trailing: String::new(),
        starts_closed: true,
    };
    let mut hidden = card(9);
    hidden.look.paint = Some(Box::new(Paint { is_hidden: Some(true), ..Paint::default() }));
    let two = node(Kind::Row, vec![card(6), card(7)]);
    let words = text(TextStyle::Label, "Yesterday");
    let list = node(Kind::list(40, 400.0, 4), vec![words, card(5), two]);
    let clips = Kind::Clips { clips: vec![ClipId(2), ClipId(3)], in_one_line: false };
    let parts = vec![
        card(1),
        hidden,
        node(clips, Vec::new()),
        node(folded, vec![card(8)]),
        node(picture_of(10), Vec::new()),
        list,
    ];
    let mut harness = bench(node(Kind::Column, parts));
    harness.state_mut().stage.gone = vec![ClipId(3)];
    harness.run();
    let order = &harness.state().stage.order;
    let clip = |at, clip| (at, Some(ClipId(clip)));
    let all = [
        clip([0, 0, 0], 1),
        clip([1, 0, 0], 2),
        clip([2, 0, 0], 10),
        ([3, 4, 0], None),
        clip([3, 5, 0], 5),
        clip([3, 6, 0], 6),
        clip([3, 6, 1], 7),
    ];
    assert_eq!((&*order.clips, &*order.lists), (&all[..], &[(3, 40)][..]));
}

#[test]
fn what_has_no_room_in_one_line_does_not_stand_there() {
    let clips = Kind::Clips { clips: (1..=40).map(ClipId).collect(), in_one_line: true };
    let harness = bench(node(clips, Vec::new()));
    let seen = harness.get_all_by_role(Role::Button).count();
    assert!((1..40).contains(&seen));
    assert_eq!(harness.state().stage.order.clips.len(), seen);
}
