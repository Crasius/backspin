//! What a tool sees of a view beside its picture ([`bsp_view::Probe`]), on the smallest painter.

mod painter;

use std::rc::Rc;

use backspin_contract::drawing::Color;
use backspin_contract::view::{
    Behaviour, Cond, Fill, Kind, Node, On, Paint, Range, State, Weight, When,
};
use bsp_view::{Drawn, Filled, Forced, Probe, Rgba, applies};
use painter::{Tiny, on, text, with};

const REST: Color = Color::Rgba(10, 10, 10, 255);
const HOVERED: Color = Color::Rgba(20, 20, 20, 255);
const STILL: Color = Color::Rgba(30, 30, 30, 255);

fn filled(own: Color) -> Paint {
    Paint { fill: Some(vec![Fill::Color(own)]), ..Paint::default() }
}

/// A row that is clicked and looks another way under the pointer and with less motion.
fn row(source: &str) -> Node {
    let row = with(on(Kind::Row, On::Click, 1), vec![text("Ahri")]);
    let mut own = Node { source: source.to_owned(), ..row };
    own.look.paint = Some(Box::new(filled(REST)));
    let when = |state, color| When { on: Cond::Is(state), paint: filled(color), ..When::default() };
    own.look.when = vec![when(State::Hover, HOVERED), when(State::LessMotion, STILL)];
    own
}

fn fills(stage: &Tiny) -> Vec<Rgba> {
    let one = |own: &bsp_view::Surface| match own.fills[..] {
        [Filled::Color(own)] => Some(own),
        _ => None,
    };
    stage.surfaces.iter().filter_map(one).collect()
}

/// A frame of `node`, already in the states it says itself.
fn frame(mut node: Node, forced: Forced, lists: bool) -> (Tiny, Vec<Drawn>) {
    forced.say(&mut node);
    let probe = Rc::new(Probe::new(forced));
    probe.lists(lists);
    let mut stage = Tiny::default();
    stage.probe = Some(Rc::clone(&probe));
    let stage = stage.next(&node);
    let drawn = probe.take();
    (stage, drawn)
}

#[test]
fn a_look_has_a_state_that_is_put_on_it_as_if_a_hand_had_brought_it() {
    let [rest, hovered, still] = [10, 20, 30].map(|own| Rgba([own, own, own, 255]));
    let page = || with(Kind::Column.into(), vec![row("a:1"), row("a:2")]);
    let seen = |states: &[State]| {
        let forced = Forced::all(states.iter().copied());
        fills(&frame(page(), forced, false).0)
    };
    assert_eq!(seen(&[]), [rest, rest]);
    assert_eq!(seen(&[State::Hover]), [hovered, hovered]);
    assert_eq!(seen(&[State::LessMotion]), [still, still], "what is around it as well");
    assert_eq!(seen(&[State::Hover, State::Disabled]), [rest, rest], "never both");
    let one = Forced::all([State::Hover]).only("a:2");
    assert_eq!(fills(&frame(page(), one, false).0), [rest, hovered]);
}

#[test]
fn what_says_nothing_itself_shows_a_state_in_the_colours_of_the_theme() {
    let label = "Save".into();
    let button = Kind::Button { label, icon: None, weight: Weight::Normal, is_busy: false };
    for node in [on(button, On::Click, 1), on(Kind::Row, On::Click, 1)] {
        let node = with(node, vec![text("words")]);
        let count = |states: &[State]| {
            let forced = Forced::all(states.iter().copied());
            frame(node.clone(), forced, false).0.surfaces.len()
        };
        assert_eq!(count(&[]), 0);
        assert_eq!(count(&[State::Pressed]), 1, "a tint");
        assert_eq!(count(&[State::FocusSeen]), 1, "the ring");
    }
    let mut dial = with(Kind::Row.into(), vec![text("words")]);
    dial.look.does = Some(Box::new(Behaviour::Range(Range { most: 1.0, ..Range::default() })));
    let count = |state| frame(dial.clone(), Forced::all([state]), false).0.surfaces.len();
    assert_eq!([count(State::FocusSeen), count(State::Hover)], [1, 0], "a ring and no ground");
    assert_eq!(applies(&dial), [State::FocusSeen]);
}

#[test]
fn what_was_drawn_is_listed_with_its_states_and_the_lines_that_count() {
    let page = with(Kind::Column.into(), vec![row("a:1"), text("Zed")]);
    let hover = || Forced::all([State::Hover]);
    assert!(frame(page.clone(), hover(), false).1.is_empty(), "nobody asked for it");
    let (stage, drawn) = frame(page, hover(), true);
    let kinds: Vec<&str> = drawn.iter().map(|own| own.kind.as_str()).collect();
    assert_eq!(kinds, ["Column", "Row", "Text", "Text"], "from the bottom up");
    let row = &drawn[1];
    assert_eq!((row.source.as_str(), row.size), ("a:1", row.rect.size()));
    assert!(row.rect.holds(stage.at("Ahri").unwrap().center()));
    assert!(row.states.contains(&State::Hover) && !row.states.contains(&State::Pressed));
    let [fill] = &row.lines[..] else { panic!("only a fill is said: {:?}", row.lines) };
    assert_eq!((fill.what, fill.by.as_str()), ("fill", "when(Hover)"));
    assert_eq!(fill.over, ["base"]);
    assert!((row.room.x - painter::PAGE.width()).abs() < 0.1);
}
