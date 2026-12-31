//! How a view looks while something is carried over it, on the smallest painter.

mod painter;

use std::sync::Arc;

use backspin_contract::view::{Align, Drop, Kind, Node, On, Space, Spot, Takes, Value};
use bsp_view::{Carried, Mark, Pos};
use painter::{Tiny, on, text, with};

/// A card of 40 points that is dragged by its name and put in order.
fn card(name: &str, action: u32) -> Node {
    let mut own = with(on(Kind::Column, On::Drop, action), vec![text(name)]);
    own.key = name.into();
    own.look.drags = Some(name.into());
    own.look.height = Some(40.0);
    own.look.takes = Some(Takes { beside: "Move here".into(), ..Takes::default() });
    own
}

/// Cards below each other with 8 points between them.
fn pile(names: &[&str]) -> Node {
    let cards = names.iter().zip(1..).map(|(name, action)| card(name, action)).collect();
    let mut own = with(Kind::Column.into(), cards);
    own.key = names.concat();
    own.look.gap = Some(Space::Small);
    own
}

fn carries(mut stage: Tiny, item: &str, others: &[&str]) -> Tiny {
    let others = others.iter().map(|own| (*own).to_owned()).collect();
    stage.carried = Some(Arc::new(Carried::Item { addon: "a".into(), item: item.into(), others }));
    stage
}

/// How far down the words of the cards stand, in the order they were asked for.
fn tops<const N: usize>(stage: &Tiny, names: [&str; N]) -> [f32; N] {
    names.map(|own| stage.at(own).expect("it is drawn").min.y)
}

/// The next frame with the pointer there, and the one that shows what came of it.
fn over(mut stage: Tiny, view: &Node, at: Pos) -> Tiny {
    stage.pointer = Some(at);
    stage.next(view).next(view)
}

const ALL: [&str; 3] = ["one", "two", "three"];

#[test]
fn the_neighbours_make_room_and_what_was_let_go_of_waits_there() {
    let view = pile(&ALL);
    let stage = Tiny::default().next(&view);
    let home = tops(&stage, ALL);
    let step = home[1] - home[0];
    let at = |y: f32| Pos::new(20.0, home[0] + y);

    let stage = over(carries(stage, "three", &[]), &view, at(2.0 * step + 5.0));
    assert!(stage.landing.is_none(), "it is where it was");
    let stage = over(stage, &view, at(2.0));
    let landing = stage.landing.as_ref().expect("it lands before the first");
    assert_eq!((landing.mark, landing.says.as_str()), (Mark::Open, "Move here"));
    assert_eq!(tops(&stage, ["three", "one", "two"]), home, "as it will be");
    let shifts: Vec<[f32; 2]> = stage.groups.iter().map(|own| own.shift).collect();
    assert_eq!(shifts, [[0.0, -step]; 2], "both others are seen where they stood");

    // The pointer is over the free place now, over the lower half of where the first one stood.
    let mut stage = over(stage, &view, at(30.0));
    assert_eq!(tops(&stage, ["three", "one", "two"]), home, "it stays");
    stage.now += 1.0;
    let mut stage = stage.next(&view);
    assert!(stage.groups.is_empty() && stage.due.is_none(), "and stands still");

    stage.lets_go = true;
    let mut stage = stage.next(&view);
    let drop = Drop { item: Some("three".into()), spot: Spot::Before, ..Drop::default() };
    assert_eq!(stage.takes(), [(1, Value::Drop(drop))]);
    stage.now += 0.1;
    let mut stage = stage.next(&view);
    assert_eq!(tops(&stage, ["three", "one", "two"]), home, "the add-on has not answered yet");

    stage.answers += 1;
    let stage = stage.next(&pile(&["three", "one", "two"]));
    assert_eq!(tops(&stage, ["three", "one", "two"]), home);
    assert!(stage.groups.is_empty(), "nothing moves: it was there already");
}

#[test]
fn an_add_on_that_says_no_has_all_of_it_glide_back() {
    let view = pile(&ALL);
    let stage = Tiny::default().next(&view);
    let home = tops(&stage, ALL);
    let stage = carries(stage, "three", &[]).next(&view);
    let mut stage = over(stage, &view, Pos::new(20.0, home[0] + 2.0));
    stage.now += 1.0;
    stage.lets_go = true;
    let mut stage = stage.next(&view);
    stage.answers += 1;
    let stage = stage.next(&view);
    assert_eq!(tops(&stage, ALL), home);
    assert_eq!(stage.groups.len(), 3, "the two that had made room, and what was put there");
}

#[test]
fn what_goes_together_goes_into_the_next_column_and_the_first_closes() {
    let mut view = with(Kind::Row.into(), vec![pile(&ALL), pile(&["four", "five"])]);
    view.look.align = Align::Start;
    let stage = Tiny::default().next(&view);
    let home = tops(&stage, ALL);
    let left = stage.at("four").expect("the second column").min;
    let stage = carries(stage, "three", &["one"]).next(&view);
    let stage = over(stage, &view, Pos::new(left.x + 2.0, home[1] + 2.0));
    assert_eq!(tops(&stage, ["two"]), [home[0]], "alone in the first");
    let all = ["four", "three", "one", "five"];
    let step = home[1] - home[0];
    assert_eq!(tops(&stage, all), [0.0, 1.0, 2.0, 3.0].map(|at| home[0] + at * step));
    // The columns are as wide as their words, so the second begins somewhere else now.
    let left = stage.at("four").expect("the second column").min;
    let is_below = |own: &str| stage.at(own).is_some_and(|own| (own.min.x - left.x).abs() < 0.1);
    assert!(all.into_iter().all(is_below), "in the second");
}

/// From another view of the add-on there is nothing to put there: the painter marks the place.
#[test]
fn what_stands_in_no_view_opens_no_place() {
    let view = pile(&ALL);
    let stage = Tiny::default().next(&view);
    let home = tops(&stage, ALL);
    let stage = carries(stage, "elsewhere", &[]).next(&view);
    let stage = over(stage, &view, Pos::new(20.0, home[1] + 2.0));
    let landing = stage.landing.as_ref().expect("it is taken all the same");
    assert!(matches!(landing.mark, Mark::Line { .. }), "{:?}", landing.mark);
    assert_eq!(tops(&stage, ALL), home);
}
