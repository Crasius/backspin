//! Where an add-on's words put things, on the smallest painter.

mod painter;

use backspin::prelude::*;
use backspin::test::TestApp;
use bsp_view::{Filled, Rgba};
use painter::{LETTER, Tiny};

/// Shows whatever a test makes.
#[derive(Default)]
struct Any;

type Make = fn() -> View;

const STACK: Make = || {
    let word = |own: &'static str| text(own).at(0.5, 0.0);
    let all = stack((word("ab"), word("cd").by(0.0, 0.0), word("ef").by(1.0, 0.0)));
    column(all.width(200.0).height(60.0))
};
const BOARD: Make = || {
    let columns = column((text("one"), text("two").height(40.0)));
    let columns = columns.when(wide(300.0), |own| own.across().align(Align::End));
    column(columns.width(400.0))
};
const LANES: Make = || {
    let lanes = scroll((text("lane").width(700.0), text("next"))).scrolls(Scrolls::across());
    column(row((text("name").width(60.0), lanes.grow())).gap(0.0).width(200.0).height(16.0))
};
const ZOOMED: Make = || {
    let zoomed = row((text("from").grow(), text("to"))).width(share(2.0));
    column(scroll(zoomed).scrolls(Scrolls::across()).width(200.0))
};
const LEVEL: Make = || {
    let level = value("level", 75.0, 0.0..=100.0);
    let ends = [Color::Rgba(0, 0, 0, 255), Color::Rgba(200, 100, 0, 255)];
    let fill = level.colors([(50.0, ends[0]), (100.0, ends[1])]);
    column(()).size(10.0).fill(fill)
};

const FRAMED: Make = || {
    let ground = column(()).width(share(1.0)).height(40.0).fill(Tone::Accent);
    column(column(ground).width(80.0).edge(2.0, Tone::Good).cuts())
};
/// A button that is all of a view, with something open to the right of it.
const OPENED: Make = || {
    let is_open = flag("open").starts_on();
    button("abcd").opens_at(Side::Right, &is_open, text("ef")).on_click(is_open.flip())
};
/// A field whose value will not do.
const WRONG: Make = || text_field("ab").named("cd").invalid("no such name").into_view();

impl Addon for Any {
    fn setup(app: &mut Setup<Self>) {
        for (name, make) in [
            ("stack", STACK),
            ("board", BOARD),
            ("lanes", LANES),
            ("zoomed", ZOOMED),
            ("level", LEVEL),
            ("framed", FRAMED),
            ("opened", OPENED),
            ("wrong", WRONG),
        ] {
            app.page(name, name, move |_: &Self| make());
        }
    }
}

fn drawn(name: &str) -> Tiny {
    let mut app = TestApp::<Any>::new();
    let tree = app.page(name).tree().clone();
    Tiny::default().next(&tree)
}

#[track_caller]
fn left(stage: &Tiny, words: &str) -> f32 {
    stage.at(words).expect("it is drawn").min.x
}

#[test]
fn what_stands_in_a_stack_says_which_point_of_it_stands_there() {
    let stage = drawn("stack");
    let (middle, wide) = (100.0, 2.0 * LETTER);
    let lefts = ["ab", "cd", "ef"].map(|own| left(&stage, own));
    assert_eq!(lefts, [middle - wide / 2.0, middle, middle - wide]);
}

#[test]
fn a_column_that_is_a_row_where_it_is_wide_says_there_where_its_children_stand() {
    let stage = drawn("board");
    let [one, two] = ["one", "two"].map(|own| stage.at(own).expect("it is drawn"));
    assert!(one.min.x < two.min.x, "beside each other");
    assert!(one.min.y > two.min.y, "the low one at the foot");
}

#[test]
fn what_scrolls_across_stays_beside_what_names_it() {
    let stage = drawn("lanes");
    let [name, lane, next] = ["name", "lane", "next"].map(|own| stage.at(own).expect("drawn"));
    assert_eq!(
        (name.min.y.to_bits(), lane.min.x.to_bits()),
        (lane.min.y.to_bits(), 60_f32.to_bits())
    );
    assert!(next.min.x > 700.0, "as wide as it likes");
}

/// Regression: a share was as wide as what is in it, so a drawing was as wide as its units.
#[test]
fn a_share_of_what_scrolls_across_is_one_of_what_is_seen() {
    let to = drawn("zoomed").at("to").expect("it is drawn");
    assert_eq!(to.max.x, 400.0, "twice the 200 points that are seen");
}

#[test]
fn a_colour_follows_a_value() {
    let fills = drawn("level").surfaces.into_iter().flat_map(|own| own.fills).collect::<Vec<_>>();
    assert_eq!(fills, [Filled::Color(Rgba([100, 50, 0, 255]))], "half of the way between two");
}

/// Regression: a frame around a picture or a colour that fills it was not seen.
#[test]
fn the_line_around_what_is_cut_goes_over_what_is_in_it() {
    let all: Vec<_> = drawn("framed").surfaces;
    let seen: Vec<_> = all.iter().map(|own| (own.fills.len(), own.line.is_some())).collect();
    assert_eq!(seen, [(0, false), (1, false), (0, true)]);
}

/// Regression: the hover, the ring and what opened from it went by the width of the view.
#[test]
fn what_opens_from_a_button_stands_beside_the_button_and_not_beside_its_view() {
    let at = left(&drawn("opened"), "ef");
    assert!((4.0 * LETTER..120.0).contains(&at), "{at}");
}

/// Regression: nobody saw of one of the app's fields that its value will not do.
#[test]
fn a_field_with_a_wrong_value_has_a_line_around_it() {
    let lines = drawn("wrong").surfaces.iter().filter(|own| own.line.is_some()).count();
    assert_eq!(lines, 1);
}
