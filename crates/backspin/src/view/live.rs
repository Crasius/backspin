//! Values that live in the app, by a name in the view: a flag, a number, a clock, the pointer. The
//! user changes them, looks and words follow them, and all of it goes on while the add-on is busy.
//!
//! ```ignore
//! let more = flag("more");
//! column((
//!     button("Details").on_click(more.flip()),
//!     details.when(more.is_off(), Roomed::gone).eases(160),
//! ))
//! ```
//!
//! - A value is there for as long as a view on the screen names it. What has to outlive that is a
//!   [`State`], which a flag can follow: `flag("more").of(&self.is_open)`.
//! - **The same name is the same value.** In [`each`] and [`list`](super::list) every row has its
//!   own; elsewhere [`scope`] makes room for one more of the same.
//! - [`local`] is a value of the add-on that belongs to the view: for a function that remembers
//!   something. What has handlers of its own besides is a [`Component`](crate::component::Component).

use std::cell::RefCell;
use std::ops::RangeInclusive;
use std::panic::Location;
use std::rc::Rc;

use backspin_contract::clip::Span;
use backspin_contract::drawing::Color;
use backspin_contract::view::{
    Amount, Cond, Ease, Effect, Fill, Follows, Form, HandAt, Live, LiveValue, Run, Says, Stop,
    Value,
};

use super::hands::Does;
use super::rich::Piece;
use super::style::Style;
use super::when::While;
use super::{IntoView, View};
use crate::action::{Action, FromValue, Handler, Hears, Reaction, Work, both, parts, way, work};
use crate::run;
use crate::state::{Bind, Changeable, State};

/// A value of the view that is being drawn, as it goes to the app.
pub(crate) struct Draft {
    pub live: Live,
    pub handler: Option<Handler>,
    /// What a [`Player`](super::Player) tells besides. Each of the two is there once, however often a
    /// view asks for the player.
    pub on_reach: Option<Handler>,
}

/// A value by its name; the same one for the same name.
type Own = Rc<RefCell<Draft>>;

pub(super) fn declare(name: impl ToString, start: LiveValue) -> Own {
    run::live(&name.to_string(), |key| Draft {
        live: Live { key, value: start, ..Live::default() },
        handler: None,
        on_reach: None,
    })
}

fn heard<T: 'static, A: FromValue, M: 'static>(own: &Own, reaction: impl Hears<T, A, M>) {
    if let (Some(handler), _) = parts(reaction) {
        let mut own = own.borrow_mut();
        own.handler = Some(match own.handler.take() {
            Some(before) => both(before, handler),
            None => handler,
        });
    }
}

fn bind<V: FromValue>(own: &Own, value: &impl Bind<V>) {
    let value = value.clone();
    let put = Handler::new(move |sent| {
        if let Some(sent) = V::from_value(sent) {
            value.put(sent);
        }
        None
    });
    own.borrow_mut().handler = Some(put);
}

/// Something that is on or off in the app: whether more is shown, whether a menu is open.
pub fn flag(name: impl ToString) -> Flag {
    Flag(declare(name, LiveValue::Flag(false)))
}

/// See [`flag`].
#[derive(Clone)]
pub struct Flag(Own);

impl Flag {
    /// It is on when the view opens.
    #[must_use]
    pub fn starts_on(self) -> Self {
        self.0.borrow_mut().live.value = LiveValue::Flag(true);
        self
    }

    /// Follows a value of the add-on, both ways.
    #[must_use]
    pub fn of(self, value: &impl Bind<bool>) -> Self {
        self.0.borrow_mut().live.value = LiveValue::Flag(value.bound());
        bind(&self.0, value);
        self
    }

    /// Hears when the user changed it: `fn opened(&self, is_on: bool)`.
    #[must_use]
    pub fn on_change<T: 'static, M: 'static>(self, reaction: impl Hears<T, bool, M>) -> Self {
        heard(&self.0, reaction);
        self
    }

    /// Makes it what it was not.
    pub fn flip(&self) -> Does {
        Does(Effect::Flip(self.key()))
    }

    pub fn on(&self) -> Does {
        Does(Effect::Set(self.key(), 1.0))
    }

    pub fn off(&self) -> Does {
        Does(Effect::Set(self.key(), 0.0))
    }

    /// For a `when`.
    pub fn is_on(&self) -> While<Style> {
        self.between(1.0, 1.0)
    }

    /// For a `when`.
    pub fn is_off(&self) -> While<Style> {
        self.between(0.0, 0.0)
    }

    pub(super) fn key(&self) -> String {
        self.0.borrow().live.key.clone()
    }

    pub(super) fn is_on_now(&self) -> bool {
        self.0.borrow().live.value == LiveValue::Flag(true)
    }
}

impl Read for Flag {
    fn reading(&self) -> Reading {
        let at = if self.is_on_now() { 1.0 } else { 0.0 };
        Reading { key: self.key(), at, ..Reading::default() }
    }
}

/// A number in the app, which a [`range`](super::range) turns and looks outside of it follow:
///
/// ```ignore
/// let gain = value("gain", 40.0, 0.0..=100.0);
/// row((range("Gain", &gain, 0.0..=100.0).face(knob), text(gain.says("{} %"))))
/// ```
pub fn value(name: impl ToString, start: f64, within: RangeInclusive<f64>) -> Number {
    let (least, most) = within.into_inner();
    Number { own: declare(name, LiveValue::Number(start)), least, most }
}

/// See [`value`].
#[derive(Clone)]
pub struct Number {
    own: Own,
    least: f64,
    most: f64,
}

impl Number {
    /// Runs to a new value instead of jumping there.
    #[must_use]
    pub fn eases(self, ease: impl Into<Ease>) -> Self {
        self.own.borrow_mut().live.ease = Some(ease.into());
        self
    }

    /// Hears when the user changed it.
    #[must_use]
    pub fn on_change<T: 'static, M: 'static>(self, reaction: impl Hears<T, f64, M>) -> Self {
        heard(&self.own, reaction);
        self
    }

    pub fn set(&self, to: f64) -> Does {
        Does(Effect::Set(self.key(), to))
    }

    fn key(&self) -> String {
        self.own.borrow().live.key.clone()
    }

    fn at(&self) -> f64 {
        match self.own.borrow().live.value {
            LiveValue::Number(at) => at,
            _ => self.least,
        }
    }
}

impl Read for Number {
    fn reading(&self) -> Reading {
        Reading::new(self.key(), self.at(), (self.least, self.most))
    }
}

impl Bind<f64> for Number {
    fn bound(&self) -> f64 {
        self.at()
    }

    /// The app has it already.
    fn put(&self, _: f64) {}

    fn live(&self) -> Option<String> {
        Some(self.key())
    }
}

impl Changeable<f64> for Number {}

/// Two numbers in the app, across and down, which a [`point`](super::point) moves and looks outside
/// of it follow: a colour, the part of a picture that is seen, a stick.
///
/// ```ignore
/// let at = place("at", [0.5, 0.5], [0.0..=1.0, 0.0..=1.0]);
/// row((point("Focus", &at, [0.0..=1.0, 0.0..=1.0]).face(|_, _| frame()), text(at.x().says("{}"))))
/// ```
pub fn place(name: impl ToString, start: [f64; 2], within: [RangeInclusive<f64>; 2]) -> Position {
    let within = within.map(RangeInclusive::into_inner);
    Position { own: declare(name, LiveValue::Place(start)), within }
}

/// See [`place`].
#[derive(Clone)]
pub struct Position {
    own: Own,
    within: [(f64, f64); 2],
}

impl Position {
    /// Runs to a new place instead of jumping there.
    #[must_use]
    pub fn eases(self, ease: impl Into<Ease>) -> Self {
        self.own.borrow_mut().live.ease = Some(ease.into());
        self
    }

    /// Hears when the user moved it.
    #[must_use]
    pub fn on_change<T: 'static, M: 'static>(self, reaction: impl Hears<T, [f64; 2], M>) -> Self {
        heard(&self.own, reaction);
        self
    }

    /// How far across it is.
    pub fn x(&self) -> Reading {
        Reading::new(self.key(), self.bound()[0], self.within[0])
    }

    /// How far down it is.
    pub fn y(&self) -> Reading {
        Reading::new(self.key(), self.bound()[1], self.within[1]).down()
    }

    fn key(&self) -> String {
        self.own.borrow().live.key.clone()
    }
}

impl Bind<[f64; 2]> for Position {
    fn bound(&self) -> [f64; 2] {
        match self.own.borrow().live.value {
            LiveValue::Place(at) => at,
            _ => self.within.map(|own| own.0),
        }
    }

    /// The app has it already.
    fn put(&self, _: [f64; 2]) {}

    fn live(&self) -> Option<String> {
        Some(self.key())
    }
}

impl Changeable<[f64; 2]> for Position {}

/// Runs from 0 to 1 in this time: a spinner, a title that comes in, a playhead.
///
/// ```ignore
/// let turn = clock("turn", secs(1)).repeats();
/// icon(Icon::SPINNER).turn(turn.over(0.0, 360.0))
/// ```
pub fn clock(name: impl ToString, length: Span) -> Clock {
    let ms = u32::try_from(length.millis()).unwrap_or(u32::MAX).max(1);
    Clock(declare(name, LiveValue::Clock { ms, is_running: true, repeats: false, at: 0.0 }))
}

/// See [`clock`].
#[derive(Clone)]
pub struct Clock(Own);

impl Clock {
    fn change(self, change: impl FnOnce(&mut bool, &mut bool, &mut f32)) -> Self {
        if let LiveValue::Clock { is_running, repeats, at, .. } =
            &mut self.0.borrow_mut().live.value
        {
            change(is_running, repeats, at);
        }
        self
    }

    /// Begins anew at its end.
    #[must_use]
    pub fn repeats(self) -> Self {
        self.change(|_, repeats, _| *repeats = true)
    }

    /// Whether it runs; it stands where it is when it does not.
    #[must_use]
    pub fn runs(self, is_on: bool) -> Self {
        self.change(|is_running, _, _| *is_running = is_on)
    }

    /// Where it begins, from 0 to 1. With less motion one that repeats stands there.
    #[must_use]
    pub fn starts_at(self, share: f32) -> Self {
        self.change(|_, _, at| *at = share)
    }

    /// Hears when it is at its end.
    #[must_use]
    pub fn on_end<T: 'static, M: 'static>(self, reaction: impl Action<T, (), M>) -> Self {
        heard(&self.0, reaction);
        self
    }

    /// It stands, or runs on.
    pub fn flip(&self) -> Does {
        Does(Effect::Flip(self.key()))
    }

    /// Goes to a share of its way.
    pub fn set(&self, to: f32) -> Does {
        Does(Effect::Set(self.key(), to.into()))
    }

    fn key(&self) -> String {
        self.0.borrow().live.key.clone()
    }
}

/// `range("Time", &time, 0.0..=1.0)` winds it, and it goes on from there.
impl Bind<f64> for Clock {
    fn bound(&self) -> f64 {
        match self.0.borrow().live.value {
            LiveValue::Clock { at, .. } => at.into(),
            _ => 0.0,
        }
    }

    /// The app has it already.
    fn put(&self, _: f64) {}

    fn live(&self) -> Option<String> {
        Some(self.key())
    }
}

impl Changeable<f64> for Clock {}

impl Read for Clock {
    fn reading(&self) -> Reading {
        let at = match self.0.borrow().live.value {
            LiveValue::Clock { at, .. } => at,
            _ => 0.0,
        };
        Reading { key: self.key(), at, ..Reading::default() }
    }
}

/// Where the pointer is over the view or the area that says `.group(name)`, in shares of it: the
/// line of a chart, a picture that is wiped open.
///
/// ```ignore
/// let over = pointer("chart").stops(xs);
/// stack((chart, line.at(over.x().over(0.0, 1.0), 0.0))).group("chart")
/// ```
pub fn pointer(group: impl ToString) -> Pointer {
    let over = group.to_string();
    let start = LiveValue::Pointer { over: over.clone(), stops: Vec::new() };
    Pointer(declare(format!("pointer {over}"), start))
}

/// See [`Pointer::picks`]: the places across, and the number of each.
struct Picks<T> {
    work: Work<T, usize>,
    stops: Vec<(f32, usize)>,
}

impl<T: 'static> Action<T, HandAt, way::Picks> for Picks<T> {
    fn reaction(self) -> Reaction<T, HandAt> {
        let Self { work, stops } = self;
        Reaction::of(move |this, hand: HandAt| {
            let near = |own: &&(f32, usize)| (own.0 - hand.part[0]).abs();
            let at = stops.iter().min_by(|a, b| near(a).total_cmp(&near(b)))?.1;
            work(this, at)
        })
    }
}

/// See [`pointer`](fn@pointer).
#[derive(Clone)]
pub struct Pointer(Own);

impl Pointer {
    /// Where it lands across, in shares: the nearest of these. The arrows walk them too, while the
    /// view has the keyboard.
    #[must_use]
    pub fn stops(self, places: impl IntoIterator<Item = f32>) -> Self {
        if let LiveValue::Pointer { stops, .. } = &mut self.0.borrow_mut().live.value {
            *stops = places.into_iter().collect();
        }
        self
    }

    /// How far across it is.
    pub fn x(&self) -> Reading {
        Reading { key: self.0.borrow().live.key.clone(), ..Reading::default() }
    }

    /// [`Pointer::stops`] at so many places with the same room between them, from one side to the
    /// other: `pointer("chart").steps(days.len())`.
    #[must_use]
    pub fn steps(self, count: usize) -> Self {
        let count = u16::try_from(count).unwrap_or(u16::MAX);
        let last = f32::from(count.saturating_sub(1).max(1));
        self.stops((0..count).map(|at| f32::from(at) / last))
    }

    /// The words of the stop it is at, one for each of [`Pointer::stops`]:
    /// `text(over.names(["Monday", "Tuesday"]))`.
    pub fn names(&self, names: impl IntoIterator<Item = impl Into<String>>) -> Piece {
        let along = match &self.0.borrow().live.value {
            LiveValue::Pointer { stops, .. } => stops.iter().zip(0_u16..).collect::<Vec<_>>(),
            _ => Vec::new(),
        }
        .into_iter()
        .map(|(stop, at)| [*stop, f32::from(at)])
        .collect();
        let form = Form::OneOf(names.into_iter().map(Into::into).collect());
        let says = Some(Says { number: self.x().follow(along), form });
        Piece::of(Run { text: "{}".into(), says, ..Run::default() })
    }

    /// How far down it is.
    pub fn y(&self) -> Reading {
        Reading { is_down: true, ..self.x() }
    }

    /// What happens on the stop it is at, for a gesture on the view with its name: `Self::jump`
    /// gets the number of the stop. `.group("gold").on(Click, over.picks(Self::jump))`. Enter does
    /// it where the arrows went.
    pub fn picks<T: 'static, M: 'static>(
        &self,
        action: impl Hears<T, usize, M>,
    ) -> impl Action<T, HandAt, way::Picks> {
        let stops = match &self.0.borrow().live.value {
            LiveValue::Pointer { stops, .. } => stops.clone(),
            _ => Vec::new(),
        };
        Picks { work: work(action), stops: stops.into_iter().zip(0..).collect() }
    }
}

/// What a value in the app is, for a look, for words and for a `when`.
#[derive(Clone, Debug)]
pub struct Reading {
    key: String,
    is_down: bool,
    at: f32,
    least: f32,
    most: f32,
}

impl Default for Reading {
    fn default() -> Self {
        Self { key: String::new(), is_down: false, at: 0.0, least: 0.0, most: 1.0 }
    }
}

impl Reading {
    #[expect(clippy::cast_possible_truncation, reason = "a look is drawn with these")]
    pub(super) const fn new(key: String, at: f64, (least, most): (f64, f64)) -> Self {
        Self { key, is_down: false, at: at as f32, least: least as f32, most: most as f32 }
    }

    /// The second number of a point: how far down.
    #[must_use]
    pub(super) const fn down(mut self) -> Self {
        self.is_down = true;
        self
    }

    fn follow(self, along: Vec<[f32; 2]>) -> Amount {
        let own = Follows { key: self.key, is_down: self.is_down, along, curves: Vec::new() };
        Amount { at: own.of(self.at).unwrap_or(self.at), follows: Some(Box::new(own)) }
    }
}

impl Read for Reading {
    fn reading(&self) -> Reading {
        self.clone()
    }
}

/// A value's place as a look keeps it.
#[expect(clippy::cast_possible_truncation, reason = "a look is no finer than this")]
pub(super) fn near(own: impl Into<f64>) -> f32 {
    own.into() as f32
}

/// What can be read of a value in the app: a [`Flag`] is 0 or 1, a [`Clock`] runs from 0 to 1.
pub trait Read {
    #[doc(hidden)]
    fn reading(&self) -> Reading;

    /// A number of a look that is `from` at the value's least and `to` at its most:
    /// `needle.turn(gain.over(-135.0, 135.0))`.
    fn over(&self, from: f32, to: f32) -> Amount {
        let own = self.reading();
        let ends = vec![[own.least, from], [own.most, to]];
        own.follow(ends)
    }

    /// A number of a look along points, `(value, number)`, the values rising:
    /// `.opacity(clock.along([(0.0, 0.0), (0.2, 1.0), (0.8, 1.0), (1.0, 0.0)]))`.
    fn along(&self, points: impl IntoIterator<Item = (f32, f32)>) -> Amount
    where
        Self: Sized,
    {
        self.reading().follow(points.into_iter().map(|(value, own)| [value, own]).collect())
    }

    /// A colour that goes with it, `(value, colour)`, the values rising, mixed between two of them:
    /// `.fill(level.colors([(0.0, Tone::Good), (80.0, Tone::Warning), (100.0, Tone::Bad)]))`.
    fn colors<C>(&self, stops: impl IntoIterator<Item = (f32, C)>) -> Fill
    where
        Self: Sized,
        C: Into<Color>,
    {
        let own = self.reading();
        let ends = vec![[own.least, own.least], [own.most, own.most]];
        let stops = stops.into_iter().map(Stop::from).collect();
        Fill::Follows { at: own.follow(ends), stops }
    }

    /// Words that say it while it changes: `text(gain.says("{} %"))`. Their room is that of the
    /// widest it can be, so nothing around them moves.
    fn says(&self, words: impl Into<String>) -> Piece
    where
        Self: Sized,
    {
        let own = self.reading();
        let ends = (own.least, own.most);
        let number = own.follow(vec![[ends.0, ends.0], [ends.1, ends.1]]);
        let says = Some(Says { number, form: Form::default() });
        Piece::of(Run { text: words.into(), says, ..Run::default() })
    }

    /// For a `when`: it is at least this.
    fn at_least(&self, from: impl Into<f64>) -> While<Style> {
        self.between(from, f64::INFINITY)
    }

    /// For a `when`: it is less than this.
    fn below(&self, below: impl Into<f64>) -> While<Style> {
        self.between(f64::NEG_INFINITY, f64::from(near(below).next_down()))
    }

    /// For a `when`: it is one of these or between them.
    fn between(&self, from: impl Into<f64>, to: impl Into<f64>) -> While<Style> {
        While::of(Cond::Live { key: self.reading().key, from: near(from), to: near(to) })
    }
}

/// A value of the add-on that belongs to the view and goes with it, by a name: what a function that
/// makes a part of a view remembers without a field in your struct.
///
/// ```ignore
/// fn counter() -> View {
///     let count = local("count", 0);
///     let more = count.clone();
///     button(count.get().to_string()).on_click(move || more.update(|count| *count += 1))
/// }
/// ```
///
/// What the user only sees change, open or closed, turned, faded, is quicker as a [`flag`] or a
/// [`value`]: the add-on is not even asked.
///
/// A function that stands in a view twice has one value for both. In [`each`] and in [`scope`] each
/// has its own, and the log names the line where neither is around them.
#[track_caller]
pub fn local<T: 'static>(name: impl ToString, start: T) -> State<T> {
    run::local(&name.to_string(), start, Location::caller())
}

/// Gives the names of [`flag`], [`value`], [`clock`] and [`local`] inside a room of their own, so
/// what a function makes can stand in a view twice. A [`Component`](crate::component::Component) has
/// that by itself.
pub fn scope<R>(id: impl ToString, make: impl FnOnce() -> R) -> R {
    run::scoped(&id.to_string(), make)
}

/// A view for each of them, each known by what `id` says of it: it keeps what is typed, open and
/// turned in it when others come and go.
///
/// ```ignore
/// column(each(&matches, |played| played.id, |played| self.card(played)))
/// ```
pub fn each<T, V: IntoView, K: ToString>(
    items: impl IntoIterator<Item = T>,
    id: impl Fn(&T) -> K,
    make: impl Fn(T) -> V,
) -> Vec<View> {
    let one = |item: T| {
        let id = id(&item).to_string();
        let step = run::Step::Row(&id).to_string();
        let mut view = run::in_step(&step, || make(item).into_view());
        view.rows.insert_str(0, &step);
        if view.key.is_empty() {
            view.key = id;
        }
        view
    };
    items.into_iter().map(one).collect()
}

impl FromValue for [f64; 2] {
    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Point(own) => Some(own),
            _ => None,
        }
    }
}
