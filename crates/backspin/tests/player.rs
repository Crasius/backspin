//! The player a view steers: what the add-on hears of it, what follows it, and what a hand does.

use backspin::contract::view::Value;
use backspin::prelude::*;
use backspin::test::{Shown, TestApp, clip};

/// A page about the scenes of a clip. It asks for the player wherever it needs it.
#[derive(Default)]
struct Scenes {
    clip: State<ClipId>,
    start: State<Span>,
    kept: State<Option<(Span, Span)>>,
    heard: State<Vec<String>>,
}

impl Addon for Scenes {
    fn setup(app: &mut Setup<Self>) {
        app.page("scenes", "Scenes", Self::page);
        app.page("two", "Two", Self::two);
    }
}

impl Scenes {
    fn player(&self) -> Player {
        player(self.clip.get())
            .starts_at(self.start.get())
            .repeats(self.kept.get().map(|(start, end)| start..end))
            .on_reach([secs(5), secs(12)], Self::entered)
            .on_settle(Self::settled)
    }

    fn page(&self) -> View {
        let length = clips::get(self.clip.get()).map_or(0.0, |clip| clip.length.secs());
        let player = self.player();
        let timeline = range("Time", &player, 0.0..=length)
            .face(|time| column(()).width(share(time.over(0.0, 1.0))));
        column((
            player.picture().named("Picture").on_click(player.play_or_pause()),
            timeline,
            text("It plays").hidden().when(player.is_playing(), Painted::shown),
            text((player.time_text().decimals(2), " of ", time_text(secs(20)).decimals(1))),
            text("The first scene")
                .hidden()
                .when(player.is_between(secs(5), secs(12)), Painted::shown),
            Buttons::new(self.player()).on_mark(Self::marked),
            text((
                "At ",
                piece("0:14").on_click((player.go_to(secs(14)), Self::said.with("0:14"))),
            )),
        ))
        .menu([entry("Mark in the menu", player.with_time(Self::marked))])
        .named("Page")
        .on(Key::M, player.with_time(Self::marked))
        .on(PointerOver, player.with_time(Self::marked))
    }

    /// The same clip twice, and each player for itself.
    fn two(&self) -> View {
        let side = |name: &str| {
            let player = scope(name, || player(self.clip.get()));
            let is_on = text(format!("{name} plays")).hidden();
            column((
                button(format!("Play {name}")).on_click(player.play()),
                is_on.when(player.is_playing(), Painted::shown),
                player,
            ))
        };
        row((side("left"), side("right")))
    }

    fn say(&self, words: String) {
        self.heard.update(|heard| heard.push(words));
    }

    fn said(&self, words: &'static str) {
        self.say(words.to_owned());
    }

    fn entered(&self, index: usize) {
        self.say(format!("scene {index}"));
    }

    fn settled(&self, time: Span) {
        self.say(format!("rests at {}", time.millis()));
    }

    fn marked(&self, time: Span) {
        self.say(format!("mark {}", time.millis()));
    }
}

/// A component that steers the player it is given.
#[component]
struct Buttons {
    player: Player,
    on_mark: Output<Span>,
}

impl Component for Buttons {
    fn view(&self) -> View {
        row((
            button("One back").on_click(self.player.step(-1)),
            button("Half as fast").on_click(self.player.speed(0.5)),
            button("Mark").on_click(self.player.with_time(&self.on_mark)),
        ))
    }
}

fn app() -> TestApp<Scenes> {
    let mut app = TestApp::<Scenes>::new();
    let ace = app.clip(Clip { length: secs(20), ..clip("cs2") });
    app.addon(|own| own.clip.set(ace));
    app
}

fn heard(page: &mut Shown<'_, Scenes>) -> Vec<String> {
    let mut all = Vec::new();
    page.outside(|app| app.addon(|own| all = own.heard.take()));
    all
}

const NOTHING: [&str; 0] = [];

#[test]
fn it_hears_what_playing_comes_to_and_where_the_user_leaves_it() {
    let mut app = app();
    let mut page = app.page("scenes");
    page.passes(secs(30));
    assert_eq!((page.player_time(), heard(&mut page)), (Span(0), Vec::new()), "nobody plays it");
    page.click("Picture").passes(secs(6));
    assert!(page.sees("It plays") && page.sees("The first scene"));
    assert!(page.sees("0:06.00") && page.sees("0:20.0"), "{}", page.text());
    // The view asks for the player four times, and the add-on hears of it once.
    assert_eq!(heard(&mut page), ["scene 0"]);
    page.click("Picture");
    assert!(!page.sees("It plays"));
    assert_eq!(heard(&mut page), ["rests at 6000"]);
    page.turns("Time", 15.0);
    assert!(!page.sees("The first scene"));
    assert_eq!(heard(&mut page), ["rests at 15000"], "the user went over the second scene");
    page.plays(secs(9));
    assert_eq!(heard(&mut page), ["rests at 20000"], "it ends with the clip");
}

#[test]
fn every_kind_of_hand_brings_the_time_the_user_sees() {
    let mut app = app();
    let mut page = app.page("scenes");
    page.player_at(secs(3));
    heard(&mut page);
    page.click("Mark");
    assert_eq!(heard(&mut page), ["mark 3000"], "a button of a component");
    page.click("Mark in the menu");
    assert_eq!(heard(&mut page), ["mark 3000"], "an entry of a menu");
    page.by_hand("Page", Key::M);
    assert_eq!(heard(&mut page), ["mark 3000"], "a key");
    page.by_hand("Page", PointerOver);
    assert_eq!(heard(&mut page), ["mark 3000"], "a pointer that comes");
    page.click("0:14");
    assert_eq!(heard(&mut page), ["rests at 14000", "0:14"]);
    page.click("One back");
    assert!(page.player_time() < secs(14));
    heard(&mut page);
    page.click("Half as fast").click("Picture").passes(secs(4)).click("Mark");
    let time = page.player_time();
    assert!(time > secs(15) && time < secs(16), "{time}");
    assert_eq!(heard(&mut page), [format!("mark {}", time.millis())]);
}

#[test]
fn a_state_brings_it_somewhere_and_bounds_it() {
    let mut app = app();
    let mut page = app.page("scenes");
    page.outside(|app| app.addon(|own| own.start.set(secs(7))));
    assert_eq!(page.player_time(), secs(7));
    assert_eq!(heard(&mut page), NOTHING, "that was the add-on itself");
    page.outside(|app| app.addon(|own| own.kept.set(Some((secs(10), secs(14))))));
    page.plays(secs(9));
    assert_eq!(page.player_time(), secs(11), "twice around, and one second");
    assert_eq!(heard(&mut page), ["scene 1", "scene 1", "rests at 11000"]);
    // One that ends before it starts is none.
    page.outside(|app| app.addon(|own| own.kept.set(Some((secs(14), secs(10))))));
    page.plays(secs(5));
    assert_eq!(page.player_time(), secs(16));
}

#[test]
fn one_of_two_players_plays() {
    let mut app = app();
    let mut page = app.page("two");
    page.click("Play left");
    assert!(page.sees("left plays") && !page.sees("right plays"));
    page.click("Play right");
    assert!(!page.sees("left plays") && page.sees("right plays"));
}

/// The app could send an old number after the view changed; a time is not made up for it.
#[test]
fn without_a_time_nobody_is_told_one() {
    let mut app = app();
    let mut page = app.page("scenes");
    let action = page.node("Page").look.hands[0].action.unwrap();
    page.act(action, Value::None);
    assert_eq!(heard(&mut page), NOTHING);
    assert_eq!(app.failed(), ["The app sent a value this handler does not take"]);
}
