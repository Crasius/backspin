//! Controls with a face of your own. The app does the pointer, the wheel, the keys, the focus and
//! the words for a screen reader; what the control looks like is any view you like.
//!
//! ```ignore
//! range("Voice gain", &self.gain, 0.0..=100.0)
//!     .unit("%")
//!     .by(Turn::Drag(140.0))
//!     .face(|at| stack((dial(), needle().turn(at.over(-135.0, 135.0)))))
//!
//! walk(Walk::Across, each(Mode::ALL, |own| own.id(), |own| {
//!     pickable(own.name(), self.mode.get() == own, tile(own)).on_click(Self::pick.with(own))
//! }))
//! ```
//!
//! The name comes first, because a face says nothing to a screen reader.

use std::ops::RangeInclusive;

use backspin_contract::view::{Behaviour, Kind, Point, Range, Turn, Walk};

use crate::state::Bind;
use crate::view::live::Reading;
use crate::view::{Children, IntoView, View};

#[track_caller]
fn face_of<V>(name: impl Into<String>, does: Behaviour, face: impl IntoView) -> View<V> {
    let mut view = face.into_view().change();
    // What has a behaviour already keeps it, and this one goes around.
    if view.look.does.is_some() {
        view = View { children: vec![view.change()], ..View::of(Kind::Stack) };
    }
    view.look.does = Some(Box::new(does));
    view.look.name = name.into();
    view
}

/// A button that looks like `face`: `pressable("Open match", card).on_click(Self::open)`.
#[track_caller]
pub fn pressable(name: impl Into<String>, face: impl IntoView) -> View {
    face_of(name, Behaviour::Press, face)
}

/// A switch that looks like `face`; `.when(Checked, ..)` says how it looks when it is on.
#[track_caller]
pub fn toggleable(
    name: impl Into<String>,
    value: &impl Bind<bool>,
    face: impl IntoView,
) -> View<bool> {
    let does = Behaviour::Toggle { is_on: Some(value.bound()) };
    face_of(name, does, face).follows(value)
}

/// One of several of which one is picked, in a [`walk`]; `.when(Checked, ..)` says how the picked
/// one looks.
#[track_caller]
pub fn pickable(name: impl Into<String>, is_picked: bool, face: impl IntoView) -> View {
    face_of(name, Behaviour::Pick { is_on: is_picked }, face)
}

/// One stop for Tab, in which the arrows go from one control to the next: tiles to pick from, a
/// bar of tools, a calendar (`Walk::Both`). Its children run as the arrows do; for more than a row
/// or a column put a [`grid`](crate::view::grid) in it.
#[track_caller]
pub fn walk(way: Walk, children: impl Children) -> View {
    let kind = if way == Walk::Across { Kind::Row } else { Kind::Column };
    let mut view = View { children: children.into_views(), ..View::of(kind) };
    view.look.does = Some(Box::new(Behaviour::Walk { way }));
    view
}

/// A number the user turns, with a face of your own: a knob, a rating, a scrubber. It follows
/// `value`, a [`State`](crate::State) of the add-on or a [`value`](crate::view::value) in the app.
#[track_caller]
pub fn range(
    name: impl Into<String>,
    value: &impl Bind<f64>,
    within: RangeInclusive<f64>,
) -> Ranging {
    let (least, most) = within.into_inner();
    let (at, live) = (value.bound(), value.live().unwrap_or_default());
    let own = Range { at, least, most, live, ..Range::default() };
    let follows = Box::new({
        let value = value.clone();
        move |view: View<f64>| view.follows(&value)
    });
    Ranging { name: name.into(), own, follows }
}

/// A [`range`] on the way to its face.
#[must_use = "it is seen once it has a `.face(..)`"]
pub struct Ranging {
    name: String,
    own: Range,
    follows: Box<dyn FnOnce(View<f64>) -> View<f64>>,
}

impl Ranging {
    /// How far an arrow goes, and where it lands.
    pub fn step(mut self, own: f64) -> Self {
        self.own.step = own;
        self
    }

    /// Said behind the number by a screen reader: `%`.
    pub fn unit(mut self, own: impl Into<String>) -> Self {
        self.own.unit = own.into();
        self
    }

    /// How the pointer turns it: the place across is the number unless this says otherwise.
    pub fn by(mut self, own: Turn) -> Self {
        self.own.by = own;
        self
    }

    /// The add-on hears it once, when the user lets go.
    pub fn told_at_the_end(mut self) -> Self {
        self.own.is_told_at_the_end = true;
        self
    }

    /// What it looks like. `at` is the number while the user turns it: looks and words that follow
    /// it do not wait for the add-on.
    #[track_caller]
    pub fn face<V: IntoView>(self, face: impl FnOnce(&Reading) -> V) -> View<f64> {
        let Self { name, own, follows } = self;
        let at = Reading::new(own.live.clone(), own.at, (own.least, own.most));
        follows(face_of(name, Behaviour::Range(own), face(&at)))
    }
}

/// A place the user moves on a surface, with a face of your own: a colour, a crop, a target. Its
/// numbers go across and down.
#[track_caller]
pub fn point(
    name: impl Into<String>,
    value: &impl Bind<[f64; 2]>,
    [across, down]: [RangeInclusive<f64>; 2],
) -> Pointing {
    let own = Point {
        at: value.bound(),
        live: value.live().unwrap_or_default(),
        least: [*across.start(), *down.start()],
        most: [*across.end(), *down.end()],
        ..Point::default()
    };
    let follows = Box::new({
        let value = value.clone();
        move |view: View<[f64; 2]>| view.follows(&value)
    });
    Pointing { name: name.into(), own, follows }
}

/// A [`point`] on the way to its face.
#[must_use = "it is seen once it has a `.face(..)`"]
pub struct Pointing {
    name: String,
    own: Point,
    follows: Box<Follows>,
}

/// Puts what is heard on the face.
type Follows = dyn FnOnce(View<[f64; 2]>) -> View<[f64; 2]>;

impl Pointing {
    /// How far an arrow goes, and where it lands, across and down.
    pub fn step(mut self, own: [f64; 2]) -> Self {
        self.own.step = own;
        self
    }

    /// The add-on hears it once, when the user lets go.
    pub fn told_at_the_end(mut self) -> Self {
        self.own.is_told_at_the_end = true;
        self
    }

    /// What it looks like; `x` and `y` are where it is while the user moves it.
    #[track_caller]
    pub fn face<V: IntoView>(self, face: impl FnOnce(&Reading, &Reading) -> V) -> View<[f64; 2]> {
        let Self { name, own, follows } = self;
        let [x, y] = [0, 1].map(|axis| {
            let ends = (own.least[axis], own.most[axis]);
            Reading::new(own.live.clone(), own.at[axis], ends)
        });
        let y = y.down();
        follows(face_of(name, Behaviour::Point(own), face(&x, &y)))
    }
}
