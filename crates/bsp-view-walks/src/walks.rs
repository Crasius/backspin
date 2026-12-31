//! The walks themselves. [`crate::walks!`] makes a test of each.

use backspin_contract::view::Button;
use bsp_view::{Event, Pos};

use crate::Screen;
use crate::board::Page;
use crate::walk::{CTRL, LEFT, NONE, Walk, beside, board};

pub fn each_way_to_press_a_row_is_heard_as_its_own<S: Screen>() {
    let mut app = board(Page::Rows);
    let mut walk = Walk::<S>::on(&mut app);
    let row = walk.at("row 2");
    walk.clicks(row).passes(1.0);
    assert_eq!(walk.heard(), ["open"]);
    walk.clicks_with(row, LEFT, CTRL).passes(1.0);
    walk.clicks_with(row, Button::Middle, NONE).passes(1.0);
    assert_eq!(walk.heard(), ["add", "queue"]);
    walk.clicks(row).clicks(row).passes(1.0);
    assert_eq!(walk.heard(), ["open", "twice"]);
    walk.presses(row).passes(0.6);
    assert_eq!(walk.heard(), ["held"]);
    walk.lets_go(row).passes(1.0);
    assert_eq!(walk.heard(), [""; 0], "letting go of it is no click");
}

pub fn a_button_in_a_row_keeps_its_click<S: Screen>() {
    let mut app = board(Page::Rows);
    let mut walk = Walk::<S>::on(&mut app);
    let play = walk.at("Play");
    walk.clicks(play).passes(1.0);
    assert_eq!(walk.heard(), ["play"], "the row around it hears nothing");
    walk.clicks_with(play, Button::Middle, NONE).passes(1.0);
    assert_eq!(walk.heard(), [""; 0]);
}

/// Regression: a view in which something changed under the pointer and nothing had a hand sent a click twice, once for the painter
/// and once for the core.
pub fn a_click_is_heard_once_whatever_else_there_is_to_hear<S: Screen>() {
    let mut app = board(Page::Plain);
    let mut walk = Walk::<S>::on(&mut app);
    walk.clicks(walk.at("one")).passes(1.0);
    assert_eq!(walk.heard(), ["one"]);
    let two = walk.at("two");
    walk.clicks(two).clicks(two).passes(1.0);
    assert_eq!(walk.heard(), ["two"]);
    drop(walk);
    let mut app = board(Page::Enter);
    let mut walk = Walk::<S>::on(&mut app);
    walk.clicks(walk.at("both")).passes(1.0);
    assert_eq!(walk.heard(), ["click"]);
}

/// Regression: a click that waited for a second one kept its number while the add-on showed another
/// view, and was lost when something else was clicked meanwhile.
pub fn a_click_that_waits_is_heard_by_who_was_clicked<S: Screen>() {
    let mut app = board(Page::Singles);
    let mut walk = Walk::<S>::on(&mut app);
    walk.clicks(walk.at("a"));
    walk.addon(|own| own.gain.set(60.0));
    walk.passes(1.0);
    assert!(walk.sees("More"));
    assert_eq!(walk.heard(), ["a"]);
    let (a, b) = (walk.at("a"), walk.at("b"));
    walk.clicks(a).clicks(b).passes(1.0);
    assert_eq!(walk.heard(), ["a", "b"]);
}

/// Regression: a drag stayed at the row's place, and another row heard its end as soon as the add-on
/// had put the rows into another order.
pub fn a_drag_is_the_rows_it_began_on_wherever_that_goes<S: Screen>() {
    let mut app = board(Page::Rows);
    let mut walk = Walk::<S>::on(&mut app);
    let row = walk.at("row 1");
    walk.drags(row, &[beside(row, 0.0, 20.0), beside(row, 0.0, 40.0)]).rests();
    let heard = walk.heard();
    assert_eq!(heard.first().map(String::as_str), Some("1 Start [0.0, 0.0]"));
    assert!(heard.last().is_some_and(|own| own.starts_with("1 End")), "{heard:?}");
    assert!(heard.iter().all(|own| own.starts_with('1')), "{heard:?}");
}

pub fn the_middle_of_a_drag_waits_until_the_add_on_has_answered<S: Screen>() {
    let mut app = board(Page::Rows);
    let mut walk = Walk::<S>::on(&mut app);
    walk.answers = false;
    let row = walk.at("row 2");
    let way: Vec<Pos> = (1..=20_u8).map(|own| beside(row, 5.0 * f32::from(own), 0.0)).collect();
    walk.drags(row, &way).rests();
    assert_eq!(walk.heard(), ["2 Start [0.0, 0.0]", "2 End [100.0, 0.0]"], "it was busy");
}

/// Regression: the middle of a drag waited for a view that never came when what it changed was seen
/// somewhere else, or nowhere.
pub fn the_middle_of_a_drag_comes_also_when_nothing_looks_new<S: Screen>() {
    let mut app = board(Page::Rows);
    let mut walk = Walk::<S>::on(&mut app);
    let row = walk.at("row 2");
    walk.presses(row);
    for step in 1..=5_u8 {
        walk.points(beside(row, 10.0 * f32::from(step), 0.0)).rests();
    }
    let heard = walk.heard();
    let expected = [10, 20, 30, 40, 50].map(|own| format!("2 Move [{own}.0, 0.0]"));
    assert_eq!(heard.first().map(String::as_str), Some("2 Start [0.0, 0.0]"));
    assert_eq!(heard.get(1..), Some(expected.as_slice()));
}

/// Regression: when the last thing with a hand went while it was dragged, nobody heard the end.
pub fn a_drag_is_cancelled_when_nothing_is_left_that_hears_it<S: Screen>() {
    let mut app = board(Page::Rows);
    let mut walk = Walk::<S>::on(&mut app);
    let row = walk.at("row 2");
    walk.presses(row).points(beside(row, 20.0, 0.0)).rests();
    walk.heard();
    walk.addon(|own| own.order.set(Vec::new()));
    walk.rests();
    assert_eq!(walk.heard(), ["2 Cancel [20.0, 0.0]"]);
    walk.addon(|own| own.order.set(vec![1, 2, 3]));
    walk.lets_go(row).passes(1.0);
    walk.clicks(walk.at("row 3")).passes(1.0);
    assert_eq!(walk.heard(), ["open"], "the hand is free again");
}

pub fn what_the_pointer_shows_moves_nothing<S: Screen>() {
    let mut app = board(Page::Looks);
    let mut walk = Walk::<S>::on(&mut app);
    let (card, more) = (walk.at("Match 3"), walk.at("More"));
    assert!(!walk.sees("Replay"));
    walk.points(card).passes(1.0);
    assert!(walk.sees("Replay"));
    assert_eq!(walk.at("More"), more, "its place was kept for it");
    walk.points(more).passes(1.0);
    assert!(!walk.sees("Replay"));
}

pub fn what_a_flag_shows_opens_gently<S: Screen>() {
    let mut app = board(Page::Looks);
    let mut walk = Walk::<S>::on(&mut app);
    let (more, below) = (walk.at("More"), walk.at("below").y);
    walk.clicks(more);
    assert!(walk.is_moving());
    walk.passes(0.1);
    let half = walk.at("below").y;
    walk.passes(1.0);
    let open = walk.at("below").y;
    assert!(below < half && half < open, "{below} {half} {open}");
    assert!(walk.sees("14 kills"));
    assert!(!walk.is_moving(), "nothing runs at rest");
    walk.clicks(more).passes(1.0);
    assert_eq!(walk.at("below").y.to_bits(), below.to_bits());
    assert!(!walk.sees("14 kills"));
}

pub fn a_range_is_turned_by_the_pointer_the_arrows_and_the_wheel<S: Screen>() {
    let mut app = board(Page::Range);
    let mut walk = Walk::<S>::on(&mut app);
    assert!(walk.sees("40 %"));
    let track = walk.find("a track");
    // Its face is two hundred points wide.
    let at = |part: f32| Pos::new(200.0f32.mul_add(part, track.min.x), track.center().y);
    walk.presses(at(0.71)).rests();
    assert!(walk.sees("70 %"));
    walk.points(at(3.0)).lets_go(at(3.0)).rests();
    assert!(walk.sees("100 %"));
    assert_eq!(walk.heard(), ["gain 70", "gain 100"]);
    walk.key("Tab").key("ArrowLeft").key("PageDown");
    assert_eq!(walk.heard(), ["gain 95", "gain 45"]);
    walk.points(at(0.5)).does(Event::Turned([0.0, -1.0], at(0.5), NONE)).rests();
    assert!(walk.sees("50 %"));
    assert_eq!(walk.heard(), ["gain 50"]);
}

pub fn what_the_add_on_says_anew_takes_the_place_of_what_the_user_made_of_it<S: Screen>() {
    let mut app = board(Page::Range);
    let mut walk = Walk::<S>::on(&mut app);
    walk.addon(|own| own.gain.set(65.0));
    walk.rests();
    assert!(walk.sees("65 %"));
}

pub fn a_part_of_a_drawing_is_pressed_where_it_is_drawn<S: Screen>() {
    let mut app = board(Page::Map);
    let mut walk = Walk::<S>::on(&mut app);
    let (over, under) = (walk.find("over it"), walk.find("under it"));
    // The drawing stands in the middle of both, two hundred points high, two points to a unit.
    let top = f32::midpoint(over.max.y, under.min.y) - 100.0;
    let at = |x: f32, y: f32| Pos::new(over.min.x + x, top + y);
    walk.clicks(at(40.0, 40.0)).clicks(at(100.0, 40.0)).clicks(at(150.0, 40.0)).rests();
    assert_eq!(walk.heard(), ["chest", "site a at [50.0, 20.0]"]);
}

/// Regression: a part of a drawing answered Enter only while the pointer was on it.
pub fn a_part_of_a_drawing_is_pressed_by_a_key_wherever_the_pointer_is<S: Screen>() {
    let mut app = board(Page::Map);
    let mut walk = Walk::<S>::on(&mut app);
    walk.points(Pos::new(630.0, 470.0));
    walk.key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["chest"]);
    walk.key("Tab").key("Space");
    assert_eq!(walk.heard(), ["site a at [30.0, 30.0]"], "in its middle");
}

/// Regression: a straight line has no width, and neither the pointer nor the keyboard found it.
pub fn a_straight_line_in_a_drawing_is_pressed_beside_it<S: Screen>() {
    let mut app = board(Page::Map);
    let mut walk = Walk::<S>::on(&mut app);
    let (over, under) = (walk.find("over it"), walk.find("under it"));
    let top = f32::midpoint(over.max.y, under.min.y) - 100.0;
    let beside = |points: f32| Pos::new(over.min.x + 190.0 - points, top + 60.0);
    walk.clicks(beside(30.0)).clicks(beside(5.0)).rests();
    assert_eq!(walk.heard(), ["wall"]);
    walk.points(Pos::new(630.0, 470.0));
    walk.key("Tab").key("Tab").key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["wall"]);
}

pub fn a_link_among_words_is_pressed_alone<S: Screen>() {
    let mut app = board(Page::Words);
    let mut walk = Walk::<S>::on(&mut app);
    let line = walk.find("Won 14 of 20");
    walk.clicks(Pos::new(line.min.x + 5.0, line.center().y)).rests();
    assert_eq!(walk.heard(), [""; 0]);
    walk.clicks(Pos::new(line.max.x - 5.0, line.center().y)).rests();
    assert_eq!(walk.heard(), ["the link"]);
}

pub fn what_opens_over_a_view_takes_the_hand_and_gives_it_back<S: Screen>() {
    let mut app = board(Page::Above);
    let mut walk = Walk::<S>::on(&mut app);
    walk.clicks(walk.at("Menu")).passes(0.5);
    walk.clicks(walk.at("Delete")).passes(0.5);
    assert_eq!(walk.heard(), ["delete"], "nothing of what lies under it");
    walk.clicks(Pos::new(600.0, 400.0)).passes(0.5);
    assert!(!walk.sees("Delete"), "a press beside it closes it");
    walk.clicks(walk.at("under it")).rests();
    assert_eq!(walk.heard(), ["under"]);
}

pub fn the_keyboard_goes_into_what_opens_and_back_to_what_opened_it<S: Screen>() {
    let mut app = board(Page::Above);
    let mut walk = Walk::<S>::on(&mut app);
    walk.key("Tab").key("Enter").passes(0.5);
    walk.key("Enter");
    assert_eq!(walk.heard(), ["delete"], "it stands on the first of what opened");
    walk.key("Escape").passes(0.5);
    assert!(!walk.sees("Delete"));
    walk.key("Enter").passes(0.5);
    assert!(walk.sees("Delete"), "the keyboard was back at what opens it");
}

pub fn the_keyboard_reaches_what_only_shows_for_it<S: Screen>() {
    let mut app = board(Page::Keys);
    let mut walk = Walk::<S>::on(&mut app);
    assert!(!walk.sees("Share"));
    walk.key("Tab").passes(0.5);
    assert!(walk.sees("Share"), "the card has the keyboard");
    walk.key("Tab").key("Enter").passes(0.5);
    assert_eq!(walk.heard(), ["share"], "and what it shows is next");
    walk.key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["card 2"]);
}

/// Regression: Enter clicked what had the keyboard and was then heard once more, by its own hand
/// for the key or by what is around it.
pub fn a_key_is_heard_once_by_the_innermost_that_has_it<S: Screen>() {
    let mut app = board(Page::Enter);
    let mut walk = Walk::<S>::on(&mut app);
    // The first stop is what is around them all, which has a hand for the key too.
    walk.key("Tab").key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["enter"], "its own hand for the key goes before a click");
    walk.key("Space");
    assert_eq!(walk.heard(), ["click"]);
    walk.key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["plain"], "what is around it does not hear it");
    walk.key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["save"], "nor for one of the app's own");
    walk.key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["around"], "it has nothing for the key");
    walk.key("Space");
    assert_eq!(walk.heard(), [""; 0], "a key clicks what has the keyboard, not what is around it");
}

pub fn tab_stops_once_at_the_tiles_and_the_arrows_go_on_from_there<S: Screen>() {
    let mut app = board(Page::Tiles);
    let mut walk = Walk::<S>::on(&mut app);
    walk.key("Tab").key("ArrowRight").key("Enter");
    assert_eq!(walk.heard(), ["tile 2"], "over the one that cannot be used");
    walk.key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["save"]);
    walk.key("Tab").key("Enter");
    assert_eq!(walk.heard(), ["tile 2"], "it comes back to the one that is picked");
}

pub fn what_cannot_be_used_hears_no_hand<S: Screen>() {
    let mut app = board(Page::Tiles);
    let mut walk = Walk::<S>::on(&mut app);
    walk.clicks(walk.at("middle")).rests();
    assert_eq!(walk.heard(), [""; 0]);
    walk.clicks(walk.at("high")).rests();
    assert_eq!(walk.heard(), ["tile 2"]);
    drop(walk);
    let mut app = board(Page::Unseen);
    let mut walk = Walk::<S>::on(&mut app);
    walk.clicks(walk.at("inside")).rests();
    assert_eq!(walk.heard(), [""; 0], "all in it cannot be used either");
}

/// Regression: what was hidden, or waited unseen for the keyboard, took the click of whoever stands
/// there.
pub fn what_nobody_sees_hears_no_hand<S: Screen>() {
    let mut app = board(Page::Unseen);
    let mut walk = Walk::<S>::on(&mut app);
    let (over, under) = (walk.find("over it"), walk.find("under it"));
    walk.clicks(Pos::new(over.min.x + 5.0, f32::midpoint(over.max.y, under.min.y))).rests();
    assert_eq!(walk.heard(), [""; 0]);
    drop(walk);
    let mut app = board(Page::Keys);
    let mut walk = Walk::<S>::on(&mut app);
    walk.key("Tab").passes(0.5);
    let share = walk.at("Share");
    walk.key("Tab").key("Tab").passes(0.5);
    // The keyboard is on the second card: that one shows its own.
    walk.clicks(share).rests();
    assert_eq!(walk.heard(), ["card 1"], "nobody saw a button there");
}

pub fn a_tip_comes_when_the_pointer_rests_and_goes_with_it<S: Screen>() {
    let mut app = board(Page::Tip);
    let mut walk = Walk::<S>::on(&mut app);
    let (kills, below) = (walk.at("14 kills"), walk.at("below"));
    walk.points(kills).passes(0.1);
    assert!(!walk.sees("two with a knife"));
    walk.passes(0.6);
    assert!(walk.sees("two with a knife"));
    walk.points(beside(below, 0.0, 200.0)).passes(0.5);
    assert!(!walk.sees("two with a knife"));
}

pub fn a_switch_shows_what_the_user_made_of_it_before_the_add_on_answers<S: Screen>() {
    let mut app = board(Page::Switch);
    let mut walk = Walk::<S>::on(&mut app);
    assert!(!walk.sees("on"));
    walk.answers = false;
    walk.clicks(walk.at("Sound")).rests();
    assert!(walk.sees("on") && walk.sees("not saved yet"));
    walk.answers = true;
    walk.rests();
    assert!(walk.sees("on") && !walk.sees("not saved yet"));
}

pub fn a_drag_says_what_it_ends_on<S: Screen>() {
    let mut app = board(Page::Ports);
    let mut walk = Walk::<S>::on(&mut app);
    let (over, under) = (walk.find("over it"), walk.find("under it"));
    let top = f32::midpoint(over.max.y, under.min.y) - 100.0;
    let at = |x: f32, y: f32| Pos::new(2.0f32.mul_add(x, over.min.x), 2.0f32.mul_add(y, top));
    for (to, port) in [((80.0, 80.0), "out"), ((20.0, 80.0), "in"), ((50.0, 50.0), "")] {
        walk.drags(at(50.0, 20.0), &[at(50.0, 60.0), at(to.0, to.1)]).rests();
        assert_eq!(walk.heard(), [format!("on {port:?}")]);
    }
}

/// Regression: a key reported the middle of the chart, and not where the arrows had gone.
pub fn a_chart_brings_the_number_under_the_hand_and_the_one_the_arrows_went_to<S: Screen>() {
    let mut app = board(Page::Chart);
    let mut walk = Walk::<S>::on(&mut app);
    let plot = walk.find("a plot");
    let at = |part: f32| Pos::new(200.0f32.mul_add(part, plot.min.x), plot.center().y);
    walk.clicks(at(0.3)).rests();
    assert_eq!(walk.heard(), ["minute 1"], "the nearest one");
    walk.key("Tab").key("ArrowRight").key("ArrowRight").key("Enter");
    assert_eq!(walk.heard(), ["minute 3"]);
}

/// Regression: a list whose head stands right above its first row asked for rows without an end.
pub fn the_names_of_the_columns_stand_above_the_rows_and_nothing_is_asked_for_twice<S: Screen>() {
    let mut app = board(Page::Rounds);
    let mut walk = Walk::<S>::on(&mut app);
    let (head, first) = (walk.at("Round"), walk.at("round 0"));
    assert_eq!((first.y - head.y).round().to_bits(), 20_f32.to_bits());
    let answered = walk.answered();
    walk.passes(0.2);
    assert_eq!(walk.answered(), answered, "all it needs is here");
}
