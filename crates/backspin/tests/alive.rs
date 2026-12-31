//! What a view does by itself, and what the add-on hears of the user's hands: states, values that
//! live in the app, gestures, faces, areas of a drawing and what a component remembers.

#![expect(clippy::needless_pass_by_value, reason = "a handler gets what it is about")]

use backspin::contract::message::Level;
use backspin::contract::view::{Behaviour, HandAt, LiveValue, Node, Value};
use backspin::prelude::*;
use backspin::test::{Shown, TestApp};

type Id = u32;

#[derive(Default)]
struct Board {
    order: State<Vec<Id>>,
    heard: State<Vec<String>>,
    gain: State<f64>,
    is_loud: State<bool>,
    which: State<&'static str>,
}

impl Addon for Board {
    fn setup(app: &mut Setup<Self>) {
        app.page("board", "Board", Self::page);
    }
}

fn counter() -> View {
    let count = local("count", 0);
    let more = count.clone();
    button(format!("counted {}", count.get())).on_click(move || more.update(|own| *own += 1))
}

impl Board {
    fn page(&self) -> View {
        match self.which.get() {
            "details" => Self::details(),
            "rows" => self.rows(),
            "faces" => self.faces(),
            "map" => Self::map(),
            "title" => {
                let time = clock("time", secs(2)).on_end(Self::said.with("over"));
                let title = text("Ace").when(time.at_least(0.5), Painted::hidden);
                column((title, button("Pause").on_click(time.flip())))
            }
            "several" => Self::several(),
            "wrong" => button("Go").trailing("3"),
            "many" => {
                let wave = || (0..5_000_u16).map(|at| (f32::from(at) / 40.0).sin());
                let two = kit::chart("Two").line("a", wave()).line("b", wave());
                column((kit::chart("One").line("a", wave()), two, kit::spark(wave())))
            }
            "large" => column((0..10_001).map(|_| text("a")).collect::<Vec<_>>()),
            _ => row(("nothing", "here")),
        }
    }

    fn details() -> View {
        let more = flag("more").on_change(Self::opened);
        column((
            button("Details").on_click(more.flip()),
            text("14 kills").when(more.is_off(), Roomed::gone).eases(160),
            small("only where it is wide").when(narrow(520.0), Roomed::gone),
            column((
                text("Match 3"),
                button("Play").hidden().when(within("card", Hover), Painted::shown),
            ))
            .group("card"),
            button("Menu")
                .opens(&flag("menu"), button("Delete").on_click(Self::said.with("delete")))
                .on_click((flag("menu").on(), Self::said.with("menu"))),
        ))
    }

    /// Everything that can be clicked, each with more than one effect in the app.
    fn several() -> View {
        let (day, night) = (flag("day").starts_on(), flag("night"));
        column((
            text("Sun").when(day.is_off(), Roomed::gone),
            text("Moon").when(night.is_off(), Roomed::gone),
            button("Later").on_click((day.flip(), night.flip())),
            text(("It gets ", piece("dark").on_click((day.flip(), night.flip())))),
            menu("More", [entry("Turn", (day.flip(), (night.flip(), Self::said.with("turned"))))]),
        ))
    }

    fn rows(&self) -> View {
        let one = |id: Id| {
            row((text(format!("row {id}")), counter()))
                .named(format!("row {id}"))
                .on(Click, Self::said.with("open"))
                .on(Click.ctrl(), Self::said.with("add"))
                .on(Click.middle(), Self::said.with("queue"))
                .on(Key::DELETE, Self::said.with("remove"))
                .on(PointerOver, Self::looked)
                .on(Drag, Self::dragged.with(id))
        };
        column(each(self.order.get(), |id| *id, one))
    }

    fn faces(&self) -> View {
        let gain = value("gain", self.gain.get(), 0.0..=100.0);
        column((
            range("Gain", &gain, 0.0..=100.0)
                .step(5.0)
                .by(Turn::Drag(140.0))
                .face(|at| {
                    icon(Icon::GEAR)
                        .turn(at.over(-135.0, 135.0))
                        .when(at.at_least(80.0), |own| own.ink(Tone::Warning))
                })
                .on_change(Self::turned),
            text(gain.says("{} %")),
            text("too loud").when(gain.below(80.0), Roomed::gone),
            toggleable(
                "Loud",
                &self.is_loud,
                icon(Icon::GEAR).when(Checked, |own| own.ink(Tone::Accent)),
            ),
            text((
                "Won ",
                piece("14").strong(),
                " of ",
                piece("20").on_click(Self::said.with("20")),
            )),
        ))
    }

    fn map() -> View {
        drawing(Drawing::new(100.0, 100.0)).area("a", |own| {
            own.rect([10.0, 10.0], [30.0, 30.0])
                .fill(Tone::Accent)
                .named("Site A")
                .on_click(Self::said.with("site a"))
                .area("chest", |own| {
                    own.circle([20.0, 20.0], 4.0).on(DoubleClick, Self::said.with("chest"))
                })
        })
    }

    fn say(&self, what: impl Into<String>) {
        self.heard.update(|own| own.push(what.into()));
    }

    fn said(&self, what: &'static str) {
        self.say(what);
    }

    fn opened(&self, is_on: bool) {
        self.say(format!("more {is_on}"));
    }

    fn looked(&self, is_over: bool) {
        self.say(format!("over {is_over}"));
    }

    fn turned(&self, to: f64) {
        self.say(format!("gain {to}"));
    }

    fn dragged(&self, id: Id, hand: HandAt) {
        if hand.phase == Phase::Start {
            // The rows change their places while the user holds one.
            self.order.update(|own| own.reverse());
        }
        self.say(format!("{id} {:?} {:?}", hand.phase, hand.total()));
    }
}

fn app(which: &'static str) -> TestApp<Board> {
    let mut app = TestApp::<Board>::new();
    app.addon(|own| {
        own.which.set(which);
        own.order.set(vec![1, 2, 3]);
        own.gain.set(40.0);
    });
    app
}

fn heard(shown: &mut Shown<'_, Board>) -> Vec<String> {
    let mut all = Vec::new();
    shown.outside(|app| app.addon(|own| all = own.heard.take()));
    all
}

#[test]
fn a_flag_shows_more_in_the_app_alone() {
    let mut app = app("details");
    let mut page = app.page("board");
    assert!(!page.sees("14 kills"));
    page.click("Details");
    assert!(page.sees("14 kills"));
    page.click("Details");
    assert!(!page.sees("14 kills"));
    assert_eq!(heard(&mut page), ["more true", "more false"], "it hears of it afterwards");
    let lives = &page.tree().look.lives;
    let keys: Vec<_> = lives.iter().map(|own| (own.key.as_str(), &own.value)).collect();
    assert_eq!(keys, [("more", &LiveValue::Flag(false)), ("menu", &LiveValue::Flag(false))]);
    assert!(lives[0].action.is_some(), "it hears when the user changes it");
}

/// The second effect was dropped without a word, and a link in words did nothing in the app at all.
#[test]
fn a_click_does_everything_it_is_given() {
    let mut app = app("several");
    let mut page = app.page("board");
    let shows = |page: &Shown<'_, Board>| [page.sees("Sun"), page.sees("Moon")];
    assert_eq!(shows(&page), [true, false]);
    for (name, expected) in
        [("Later", [false, true]), ("dark", [true, false]), ("Turn", [false, true])]
    {
        page.click(name);
        assert_eq!(shows(&page), expected, "{name}");
    }
    assert_eq!(heard(&mut page), ["turned"]);
}

#[test]
fn a_look_follows_the_pointer_the_room_and_what_is_open() {
    let mut app = app("details");
    let mut page = app.page("board");
    assert!(page.sees("only where it is wide"));
    assert!(!page.sized(519.0, 700.0).sees("only where it is wide"));
    assert!(!page.sees("Play"));
    assert!(page.hovers("Match 3").sees("Play"), "the pointer is over the card");
    assert!(!page.hovers("Details").sees("Play"));
    assert!(page.focuses("Play").sees("Play"), "Tab reaches it, and what has the keyboard is seen");

    assert!(!page.sees("Delete"));
    page.click("Menu");
    assert!(page.sees("Delete"));
    page.click("Delete");
    assert_eq!(heard(&mut page), ["menu", "delete"], "the app and the add-on both heard the first");
}

#[test]
fn the_hand_that_says_most_about_the_keys_is_heard_alone() {
    let mut app = app("rows");
    let mut page = app.page("board");
    page.click("row 2")
        .by_hand("row 2", Click.ctrl())
        .by_hand("row 2", Click.shift())
        .by_hand("row 2", Click.middle())
        .by_hand("row 2", Key::DELETE);
    assert_eq!(heard(&mut page), ["open", "add", "open", "queue", "remove"]);
}

/// Regression: the middle of a drag went by its place in the view, so it reached another row as
/// soon as the rows changed their places.
#[test]
fn who_heard_the_start_of_a_drag_hears_its_end() {
    let mut app = app("rows");
    let mut page = app.page("board");
    let hand = |phase, x| HandAt { at: [x, 0.0], grip: 7, phase, ..HandAt::default() };
    // The app drags the first row, which stands last after the first message.
    page.by_hand_at("row 1", Drag, hand(Phase::Start, 5.0));
    assert_eq!(page.tree().children[0].look.name, "row 3");
    page.by_hand_at("row 3", Drag, hand(Phase::Move, 9.0));
    page.by_hand_at("row 3", Drag, hand(Phase::End, 9.0));
    assert_eq!(heard(&mut page), ["1 Start [5.0, 0.0]", "1 Move [9.0, 0.0]", "1 End [9.0, 0.0]"]);
    // The next one begins anew.
    page.by_hand_at("row 3", Drag, HandAt { grip: 8, ..hand(Phase::Start, 1.0) });
    assert_eq!(heard(&mut page), ["3 Start [1.0, 0.0]"]);
}

#[test]
fn what_a_component_remembers_belongs_to_its_row_and_goes_with_it() {
    let mut app = app("rows");
    let mut page = app.page("board");
    let counts = |page: &Shown<'_, Board>| {
        let own = page.text();
        own.lines().filter(|own| own.starts_with("counted")).map(str::to_owned).collect::<Vec<_>>()
    };
    page.click("counted 0").click("counted 1");
    assert_eq!(counts(&page), ["counted 2", "counted 0", "counted 0"]);
    page.outside(|app| app.addon(|own| own.order.set(vec![3, 1, 2])));
    assert_eq!(counts(&page), ["counted 0", "counted 2", "counted 0"], "it went with row 1");
    page.outside(|app| app.addon(|own| own.order.set(vec![2])));
    page.outside(|app| app.addon(|own| own.order.set(vec![1, 2])));
    assert_eq!(counts(&page), ["counted 0", "counted 0"], "row 1 was gone");
}

#[test]
fn a_range_turns_a_value_that_others_follow() {
    let mut app = app("faces");
    let mut page = app.page("board");
    assert!(!page.sees("too loud"));
    page.turns("Gain", 85.0);
    assert!(page.sees("too loud"));
    assert_eq!(heard(&mut page), ["gain 85"]);

    let knob = page.node("Gain");
    let Some(Behaviour::Range(own)) = knob.look.does.as_deref() else { panic!("it is a range") };
    assert_eq!((own.least, own.most, own.step, own.live.as_str()), (0.0, 100.0, 5.0, "gain"));
    let turn = knob.look.paint.as_deref().unwrap().turn.as_ref().unwrap();
    assert_eq!(turn.at, -27.0, "where it stands in a picture");
    assert_eq!(turn.follows.as_deref().unwrap().of(100.0), Some(135.0));
}

#[test]
fn a_switch_with_a_face_and_a_link_in_words_are_heard() {
    let mut app = app("faces");
    let mut page = app.page("board");
    page.set("Loud", Value::Bool(true)).click("20");
    assert_eq!(heard(&mut page), ["20"]);
    let mut is_loud = false;
    page.outside(|app| app.addon(|own| is_loud = own.is_loud.get()));
    assert!(is_loud);
}

#[test]
fn a_clock_runs_without_the_add_on_which_hears_its_end() {
    let mut app = app("title");
    let mut page = app.page("board");
    assert!(page.sees("Ace") && !page.passes(millis(1500)).sees("Ace"));
    page.click("Pause").passes(secs(60));
    assert_eq!(heard(&mut page), [""; 0], "it stands");
    page.click("Pause").passes(millis(500)).passes(secs(60));
    assert_eq!(heard(&mut page), ["over"]);
}

#[test]
fn a_place_in_a_drawing_is_clicked_and_so_is_one_in_it() {
    let mut app = app("map");
    let mut page = app.page("board");
    assert!(page.sees("Site A"), "a screen reader says it");
    page.click("Site A").by_hand("chest", DoubleClick);
    assert_eq!(heard(&mut page), ["site a", "chest"]);
}

#[test]
fn a_word_that_does_nothing_there_is_an_error_with_its_place() {
    let mut app = app("wrong");
    app.page("board");
    let logged = app.logged();
    let (level, text) = logged.first().unwrap();
    assert_eq!(*level, Level::Error);
    assert!(text.contains(".trailing(..)") && text.contains("`button`"), "{text}");
    assert!(text.contains("alive.rs:") && text.contains("item(..)"), "{text}");
}

#[test]
fn a_view_the_app_would_refuse_is_an_error_and_a_chart_of_many_numbers_is_none() {
    let mut many = app("many");
    many.page("board");
    assert!(many.logged().is_empty(), "{:?}", many.logged());
    let mut large = app("large");
    large.page("board");
    let (level, text) = large.logged().first().unwrap();
    assert_eq!(*level, Level::Error);
    assert!(text.contains("does not show this") && text.contains("10000 nodes"), "{text}");
}

#[test]
fn while_it_is_worked_on_each_view_says_where_it_was_made() {
    let mut app = app("details");
    let page = app.page("board");
    let line = |own: &Node| own.source.rsplit_once(':').unwrap().1.parse::<u32>().unwrap();
    let tree = page.tree();
    assert!(tree.source.replace('\\', "/").contains("tests/alive.rs"), "{}", tree.source);
    assert_eq!(line(&tree.children[0]), line(tree) + 1);
    assert_eq!(line(&tree.children[1]), line(tree) + 2);
}

/// What the hand and the values of a view do, for a test.
#[derive(Default)]
struct Hands {
    gain: State<f64>,
    typed: State<String>,
    seen: State<Vec<String>>,
}

impl Addon for Hands {
    fn setup(app: &mut Setup<Self>) {
        app.page("hands", "Hands", Self::page);
    }
}

impl Hands {
    fn page(&self) -> View {
        let at = place("at", [0.5, 0.5], [0.0..=1.0, 0.0..=1.0]).on_change(Self::moved);
        let line = |name: &'static str| {
            let look = |own: Paints| own.opacity(0.5);
            card(row((
                label(name),
                small("Held").hidden().when(within(name, Dragged), Painted::shown),
            )))
            .group(name)
            .drags(name)
            .takes_order("Move here", |_: &Self, _: Carried| {})
            .when(DropOver, look)
        };
        column((
            range("Gain", &self.gain, 0.0..=100.0).face(|_| text("gain")),
            field(&self.typed).placeholder("A name"),
            point("Stick", &at, [0.0..=1.0, 0.0..=1.0]).face(|_, _| text("stick")),
            text("On the left")
                .when(at.x().below(0.4), Roomed::strong)
                .when(at.x().at_least(0.4), Roomed::gone),
            drawing(Drawing::new(20.0, 20.0))
                .area("y", |own| own.rect([0.0; 2], [9.0; 2]).named("Button Y"))
                .on(Key::RIGHT, Self::walked),
            text("Calm").hidden().when(LessMotion, Painted::shown),
            line("One"),
            line("Two"),
        ))
    }

    fn moved(&self, [x, _]: [f64; 2]) {
        self.seen.update(|own| own.push(format!("at {x}")));
    }

    fn walked(&self) {
        self.seen.update(|own| own.push("walked".into()));
    }
}

#[test]
fn a_test_has_the_hands_of_a_user() {
    let mut app = TestApp::<Hands>::new();
    let mut page = app.page("hands");
    page.types("Ace");
    page.types_in("A name", "Aces");
    assert!(!page.sees("On the left"));
    page.points("Stick", [0.2, 0.9]);
    assert!(page.sees("On the left"), "it follows in the app");
    page.by_hand("Button Y", Key::RIGHT);
    assert!(!page.sees("Calm") && page.less_motion().sees("Calm"));
    assert!(!page.sees("Held"));
    assert!(page.drags_over("One", Spot::After, "Two").sees("Held"));
    app.addon(|own| {
        assert_eq!(own.typed.get(), "Aces", "the field, not the number above it");
        assert_eq!(own.seen.get(), ["at 0.2", "walked"]);
    });
}
