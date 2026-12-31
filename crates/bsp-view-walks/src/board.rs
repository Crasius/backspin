//! The add-on the walks go through, written as anybody writes one.

#![expect(clippy::needless_pass_by_value, reason = "a handler gets what it is about")]

use backspin::contract::view::HandAt;
use backspin::prelude::*;

/// What stands on the add-on's page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    /// Three rows, each heard in every way a hand can press it, with a button in them.
    #[default]
    Rows,
    /// What only shows under the pointer, and what a flag opens.
    Looks,
    /// A range with a face of its own.
    Range,
    /// A drawing with a part inside a part.
    Map,
    /// A link among words.
    Words,
    /// What opens over the page.
    Above,
    /// What only shows when the keyboard is there.
    Keys,
    /// Tiles to pick one of, in a walk; one of them cannot be used now.
    Tiles,
    /// What says more when the pointer rests on it.
    Tip,
    /// A switch with a face of its own.
    Switch,
    /// A cable that is drawn to a port.
    Ports,
    /// A line whose places the pointer and the arrows go to.
    Chart,
    /// Many rows with the names of their columns.
    Rounds,
    /// What is only clicked, in a view where nothing has a hand of its own.
    Plain,
    /// What is clicked and hears a key too, in something that hears the same key.
    Enter,
    /// Two that wait whether a second click comes, below something that may come.
    Singles,
    /// What nobody sees, and what nobody can use because of what it stands in.
    Unseen,
}

#[derive(Default)]
pub(crate) struct Board {
    pub page: State<Page>,
    pub order: State<Vec<u32>>,
    pub heard: State<Vec<String>>,
    pub gain: State<f64>,
    pub tile: State<usize>,
    pub is_on: State<bool>,
}

impl Addon for Board {
    fn setup(app: &mut Setup<Self>) {
        app.page("board", "Board", Self::shown);
    }
}

impl Board {
    fn shown(&self) -> View {
        match self.page.get() {
            Page::Rows => self.rows(),
            Page::Looks => Self::looks(),
            Page::Range => self.range(),
            Page::Map => Self::map(),
            Page::Words => {
                let link = piece("20").on_click(Self::said.with("the link"));
                column(text(("Won ", piece("14").strong(), " of ", link)))
            }
            Page::Above => Self::above(),
            Page::Keys => Self::keys(),
            Page::Tiles => self.tiles(),
            Page::Tip => column((text("14 kills").tip(text("two with a knife")), text("below"))),
            Page::Switch => self.switch(),
            Page::Ports => Self::ports(),
            Page::Chart => {
                let over = pointer("plot").stops([0.0, 0.25, 0.5, 0.75, 1.0]);
                let plot = text("a plot").width(200.0).height(20.0).group("plot");
                column(plot.on(Click, over.picks(Self::minute)))
            }
            Page::Rounds => list(200, 20.0, |at| text(format!("round {at}"))).head(text("Round")),
            Page::Plain => column((
                text("one")
                    .when(Hover, |own| own.edge(1.0, Color::Text))
                    .on_click(Self::said.with("one")),
                text("two").on_double_click(Self::said.with("two")),
            )),
            Page::Enter => Self::enter(),
            Page::Singles => self.singles(),
            Page::Unseen => Self::unseen(),
        }
    }

    fn enter() -> View {
        let both = text("both").on_click(Self::said.with("click"));
        column((
            both.on(Key::ENTER, Self::said.with("enter")),
            text("plain").on(Click, Self::said.with("plain")),
            button("Save").on_click(Self::said.with("save")),
            text("card").on(Key::DELETE, Self::said.with("delete")),
        ))
        .on(Key::ENTER, Self::said.with("around"))
        .on(Click, Self::said.with("all"))
    }

    fn singles(&self) -> View {
        let is_more = self.gain.get() > 50.0;
        let more = is_more.then(|| button("More").on_click(Self::said.with("more")));
        let single = |name: &'static str| text(name).on(SingleClick, Self::said.with(name));
        column((more, single("a"), single("b")))
    }

    fn unseen() -> View {
        column((
            text("over it"),
            text("ghost").hidden().on(Click, Self::said.with("ghost")),
            text("under it"),
            column(text("inside").on(Click, Self::said.with("inside"))).disabled("Not now"),
        ))
    }

    fn rows(&self) -> View {
        let one = |id: u32| {
            row((text(format!("row {id}")), button("Play").on_click(Self::said.with("play"))))
                .on(Click, Self::said.with("open"))
                .on(Click.ctrl(), Self::said.with("add"))
                .on(Click.middle(), Self::said.with("queue"))
                .on(DoubleClick, Self::said.with("twice"))
                .on(Hold.ms(500), Self::said.with("held"))
                .on(Drag, Self::dragged.with(id))
        };
        column(each(self.order.get(), |id| *id, one))
    }

    fn looks() -> View {
        let more = flag("more");
        column((
            column((
                text("Match 3"),
                text("Replay").hidden().when(within("card", Hover), Painted::shown),
            ))
            .group("card"),
            button("More").on_click(more.flip()),
            text("14 kills").when(more.is_off(), Roomed::gone).eases(200),
            text("below"),
        ))
    }

    fn range(&self) -> View {
        let gain = value("gain", self.gain.get(), 0.0..=100.0);
        column((
            range("Gain", &gain, 0.0..=100.0)
                .step(5.0)
                .face(|_| text("a track").width(200.0).height(20.0))
                .on_change(Self::turned),
            text(gain.says("{} %")),
        ))
    }

    fn map() -> View {
        let map = drawing(Drawing::new(100.0, 100.0)).width(200.0).height(200.0);
        column((
            text("over it"),
            map.area("a", |own| {
                own.rect([0.0, 0.0], [60.0, 60.0])
                    .named("Site A")
                    .on(Click, Self::placed.with("site a"))
                    .area("chest", |own| {
                        own.circle([20.0, 20.0], 10.0)
                            .named("Chest")
                            .on_click(Self::said.with("chest"))
                    })
            })
            .area("wall", |own| {
                own.path(path([95.0, 10.0]).line([95.0, 50.0]))
                    .edge(2.0, Tone::Accent)
                    .named("Wall")
                    .on_click(Self::said.with("wall"))
            }),
            text("under it"),
        ))
    }

    fn ports() -> View {
        let map = drawing(Drawing::new(100.0, 100.0)).width(200.0).height(200.0);
        let port = |left: f32| move |own: Area| own.circle([left, 80.0], 10.0).fill(Tone::Accent);
        column((
            text("over it"),
            map.area("in", port(20.0)).area("out", port(80.0)).area("cable", |own| {
                own.circle([50.0, 20.0], 10.0).fill(Tone::Warning).on(Drag, Self::ends)
            }),
            text("under it"),
        ))
    }

    fn above() -> View {
        column((
            button("Menu")
                .opens(&flag("menu"), button("Delete").on_click(Self::said.with("delete")))
                .on_click(flag("menu").flip()),
            text("under it").on(Click, Self::said.with("under")),
        ))
    }

    fn keys() -> View {
        let card = |id: u32| {
            let share = button("Share").on_click(Self::said.with("share"));
            row((
                text(format!("card {id}")),
                row(share).hidden().when(within("card", FocusWithin), Painted::shown),
            ))
            .group("card")
            .on_click(Self::picked.with(id))
        };
        column((card(1), card(2)))
    }

    fn tiles(&self) -> View {
        let tile = |(at, name): (usize, &'static str)| {
            let is_picked = self.tile.get() == at;
            let own = pickable(name, is_picked, row(text(name))).on_click(Self::tiled.with(at));
            if at == 1 { own.disabled("Your PC cannot do that") } else { own }
        };
        let all: Vec<View> = ["low", "middle", "high"].into_iter().enumerate().map(tile).collect();
        column((walk(Walk::Across, all), button("Save").on_click(Self::said.with("save"))))
    }

    fn switch(&self) -> View {
        let face = row((
            text("Sound"),
            text("on").hidden().when(within("sound", Checked), Painted::shown),
            text("not saved yet").hidden().when(within("sound", Unsent), Painted::shown),
        ));
        column(toggleable("Sound", &self.is_on, face).group("sound"))
    }

    fn tiled(&self, at: usize) {
        self.tile.set(at);
        self.say(format!("tile {at}"));
    }

    fn say(&self, what: impl Into<String>) {
        self.heard.update(|own| own.push(what.into()));
    }

    fn said(&self, what: &'static str) {
        self.say(what);
    }

    fn picked(&self, id: u32) {
        self.say(format!("card {id}"));
    }

    fn placed(&self, what: &'static str, hand: HandAt) {
        self.say(format!("{what} at {:?}", hand.at.map(f32::round)));
    }

    fn ends(&self, hand: HandAt) {
        if hand.phase == Phase::End {
            self.say(format!("on {:?}", hand.over));
        }
    }

    fn minute(&self, at: usize) {
        self.say(format!("minute {at}"));
    }

    fn turned(&self, to: f64) {
        self.say(format!("gain {to}"));
    }

    fn dragged(&self, id: u32, hand: HandAt) {
        if hand.phase == Phase::Start {
            self.order.update(|own| own.reverse());
        }
        self.say(format!("{id} {:?} {:?}", hand.phase, hand.total().map(f32::round)));
    }
}
