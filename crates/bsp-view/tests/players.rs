//! What a view with a clip's player leaves to whoever shows that player: what a hand does to it, and when
//! the view is drawn again.

mod painter;

use backspin_contract::clip::{Span, secs};
use backspin_contract::link::Cause;
use backspin_contract::view::{
    Amount, Behaviour, Button, Cond, Effect, Follows, Form, Gesture, Hand, Held, Keys, Kind, Live,
    LiveValue, Look, Node, Paint, Played, PlayerNow, Run, Says, Steer, TextStyle, Value, When,
};
use painter::{Tiny, text, with};

/// The number of what the add-on hears of the player itself.
const TOLD: u32 = 7;

/// A page about a clip of 20 seconds, with `inside`.
fn page(reaches: Vec<Span>, inside: Vec<Node>) -> Node {
    let own = Played { length: secs(20), reaches, ..Played::default() };
    let value = LiveValue::Player(Box::new(own));
    let lives = vec![Live { key: "clip".into(), value, ease: None, action: Some(TOLD) }];
    with(Node { look: Box::new(Look { lives, ..Look::default() }), ..Kind::Column.into() }, inside)
}

/// What goes along with the clip's time.
fn along(along: Vec<[f32; 2]>) -> Amount {
    Amount {
        at: 0.0,
        follows: Some(Box::new(Follows { key: "clip".into(), along, ..Follows::default() })),
    }
}

/// The time as words.
fn time(digits: u8) -> Node {
    let number = along(vec![[0.0, 0.0], [20.0, 20.0]]);
    let says = Some(Says { number, form: Form::Time(digits) });
    let runs = vec![Run { text: "{}".into(), says, ..Run::default() }];
    Kind::Text { text: String::new(), style: TextStyle::Body, runs }.into()
}

/// A button whose hands are these.
fn button(hands: Vec<Hand>) -> Node {
    let does = Some(Box::new(Behaviour::Press));
    Node { look: Box::new(Look { hands, does, ..Look::default() }), ..text("Note") }
}

/// The stage after a frame of `node` whose player is so.
fn shown(node: &Node, player: PlayerNow) -> Tiny {
    let mut stage = Tiny::default();
    stage.player = Some(player);
    stage.next(node)
}

/// The same with the clip at `at`.
fn plays(node: &Node, at: f64) -> Tiny {
    let player = PlayerNow { at, is_playing: true, is_at_rest: false, ..PlayerNow::default() };
    shown(node, player)
}

/// The times at which the view changes, in milliseconds.
fn changes(own: &Tiny) -> Vec<i64> {
    #[expect(clippy::cast_possible_truncation, reason = "a short clip")]
    let mut all: Vec<_> = own.changes_at.iter().map(|own| (own * 1000.0).round() as i64).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Regression: a view with a player was drawn anew with every picture of the clip, also one that only asks
/// for its time when somebody clicks.
#[test]
fn a_view_is_drawn_again_when_something_in_it_changes_and_not_before() {
    let note =
        Hand { what: Gesture::default(), held: Held::default(), action: Some(1), does: Vec::new() };
    let does = vec![Effect::Play("clip".into(), false), Effect::Says("clip".into())];
    let note = button(vec![Hand { what: Gesture::Click(Button::default()), does, ..note }]);
    let quiet = plays(&page(Vec::new(), vec![note]), 5.3);
    assert_eq!(changes(&quiet), [0_i64; 0], "it needs the time when somebody clicks");
    assert_eq!(quiet.due, None);

    let shown = plays(&page(Vec::new(), vec![time(0)]), 5.3);
    assert!(shown.sees("0:05"));
    assert_eq!(changes(&shown), [4_999, 6_001]);
    // The tenth is the nearest one.
    assert_eq!(changes(&plays(&page(Vec::new(), vec![time(1)]), 5.32)), [5_249, 5_351]);

    let marked = plays(&page(vec![secs(12), secs(3)], Vec::new()), 5.3);
    assert_eq!(changes(&marked), [3_000, 12_000], "the add-on hears of them");
}

#[test]
fn a_look_that_waits_for_a_time_is_drawn_again_there() {
    let paint = Paint { opacity: Some(0.5.into()), ..Paint::default() };
    let on = Cond::Live { key: "clip".into(), from: 4.0, to: 9.0 };
    let when = vec![When { on, paint, ..When::default() }];
    let scene = Node { look: Box::new(Look { when, ..Look::default() }), ..text("scene") };
    let page = page(Vec::new(), vec![scene]);
    assert_eq!(changes(&plays(&page, 1.0)), [4_001]);
    assert_eq!(changes(&plays(&page, 5.0)), [3_999, 9_001]);
    assert_eq!(changes(&plays(&page, 9.5)), [8_999]);
}

/// A line that goes along with the clip needs no more pictures than show another place of it.
#[test]
fn what_moves_is_drawn_for_each_step_of_its_way() {
    let bar = |to: f32| {
        let paint = Paint { opacity: Some(along(vec![[0.0, 0.0], [to, 1.0]])), ..Paint::default() };
        let look = Box::new(Look { paint: Some(Box::new(paint)), ..Look::default() });
        changes(&plays(&page(Vec::new(), vec![Node { look, ..text("bar") }]), 5.0))
    };
    assert_eq!(bar(100.0), [4_899, 5_101], "a thousandth of all of it");
    assert_eq!(bar(8.0), [4_982, 5_018], "and no more often than a clip has pictures");
    assert_eq!(bar(4.0), [3_999], "it is over");
}

/// Regression: a clip that came to a moment counted as something the user did.
#[test]
fn what_playing_comes_to_is_not_the_users_doing() {
    let page = page(vec![secs(5)], Vec::new());
    let mut stage = plays(&page, 4.9);
    stage.player = Some(PlayerNow { at: 5.1, is_playing: true, ..PlayerNow::default() });
    let stage = stage.next(&page);
    assert_eq!((stage.sent, stage.causes), (vec![(TOLD, Value::Index(0))], vec![Cause::Page]));
}

/// Regression: a clip began under a pointer that rested where an answer put something new.
#[test]
fn a_pointer_that_arrives_plays_nothing() {
    let hand = |what: Gesture| Hand {
        what,
        held: Held::default(),
        action: None,
        does: vec![Effect::Flip("clip".into())],
    };
    let steered = |what: Gesture, is_click: bool| {
        let page = page(Vec::new(), vec![button(vec![hand(what)])]);
        let mut stage = shown(&page, PlayerNow::default());
        let at = stage.at("Note").expect("it is drawn").center();
        let stage = if is_click {
            stage.click(&page, at, Keys::default())
        } else {
            stage.pointer = Some(at);
            stage.next(&page).next(&page)
        };
        stage.steered
    };
    assert_eq!(steered(Gesture::Hover, false), [Steer::Play(false)]);
    assert_eq!(steered(Gesture::Click(Button::default()), true), [Steer::PlayOrPause]);
}
