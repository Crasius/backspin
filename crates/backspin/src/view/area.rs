//! A place in a drawing that can do what a view can: it has a look with states, moves, is clicked
//! and dragged, and has a name for a screen reader.
//!
//! ```ignore
//! drawing(map).area("a", |area| {
//!     area.polygon(SITE_A)
//!         .fill(Color::Tone(Tone::Accent).faded(0.2))
//!         .when(Hover, |look| look.fill(Color::Tone(Tone::Accent).faded(0.4)))
//!         .named("Site A, 14 kills")
//!         .on_click(Self::site.with(Site::A))
//! })
//! ```

use backspin_contract::drawing::{Drawing, LineStyle, Outline, Part, Shape, Step};
use backspin_contract::view::{Amount, On, Paint, Reaction};

use super::alive::{Alive, Parts, keep, with};
use super::hands::Click;
use super::style::Painted;
use crate::action::{Action, Handler, both};

/// A place in a drawing with a look, states and actions of its own: `drawing(map).area("a", |area| ..)`.
pub struct Area {
    part: Part,
    handlers: Vec<Handler>,
}

impl Painted for Area {
    fn paint_mut(&mut self) -> &mut Paint {
        self.part.look.paint.get_or_insert_default()
    }
}

impl Alive for Area {
    fn parts(&mut self) -> Parts<'_> {
        Parts { look: &mut self.part.look, handlers: &mut self.handlers }
    }

    fn answers(&mut self, on: On, handler: Handler) {
        let same = self.part.on.iter().find(|own| own.on == on);
        if let Some(before) = same.and_then(|own| self.handlers.get_mut(own.action as usize)) {
            *before = both(before.clone(), handler);
        } else {
            let action = keep(&mut self.handlers, handler);
            self.part.on.push(Reaction { on, action });
        }
    }
}

impl Area {
    pub(super) fn new(key: impl ToString) -> Self {
        Self { part: Part { key: key.to_string(), ..Part::default() }, handlers: Vec::new() }
    }

    /// The shape with its handlers put into the list of what it stands in.
    pub(super) fn into_shape(self, handlers: &mut Vec<Handler>) -> Shape {
        let Self { mut part, handlers: own } = self;
        let first = u32::try_from(handlers.len()).unwrap_or(u32::MAX);
        handlers.extend(own);
        part.each_action(&mut |action| *action += first);
        Shape::Part(Box::new(part))
    }

    fn outline(mut self, own: Outline) -> Self {
        self.part.outline = Some(own);
        self
    }

    /// Its form is a rectangle, whose corners `.corners(..)` rounds.
    #[must_use]
    pub fn rect(self, at: [f32; 2], size: [f32; 2]) -> Self {
        self.outline(Outline::Rect { at, size })
    }

    #[must_use]
    pub fn circle(self, at: [f32; 2], radius: f32) -> Self {
        self.outline(Outline::Circle { at, radius })
    }

    /// A piece of a ring around `at`, from the inner radius to the outer one and from one angle to
    /// the other, in degrees from the top the way a clock runs. An inner radius of 0 makes it a
    /// piece of a cake.
    #[must_use]
    pub fn ring(self, at: [f32; 2], (inner, outer): (f32, f32), (from, to): (f32, f32)) -> Self {
        self.outline(Outline::Ring { at, inner, outer, from, to })
    }

    /// An area with these corners.
    #[must_use]
    pub fn polygon(self, corners: impl Into<Vec<[f32; 2]>>) -> Self {
        self.outline(Outline::Polygon(corners.into()))
    }

    /// Lines and curves: [`path`]. One that is closed is an area.
    #[must_use]
    pub fn path(self, path: Path) -> Self {
        self.outline(Outline::Path { steps: path.0, reach: FOUND_WITHIN })
    }

    /// The pointer finds a line within so many points of it.
    #[must_use]
    pub fn found_within(mut self, points: f32) -> Self {
        if let Some(Outline::Path { reach, .. }) = &mut self.part.outline {
            *reach = points;
        }
        self
    }

    /// Shapes that belong to it: they fade, turn and move with it, and [`Color::INK`] in them is
    /// its ink.
    ///
    /// [`Color::INK`]: backspin_contract::drawing::Color::INK
    #[must_use]
    pub fn draws(mut self, drawing: Drawing) -> Self {
        self.part.shapes.extend(drawing.shapes);
        self
    }

    /// An area in it, over what it has so far.
    #[must_use]
    pub fn area(mut self, key: impl ToString, make: impl FnOnce(Self) -> Self) -> Self {
        let own = make(Self::new(key)).into_shape(&mut self.handlers);
        self.part.shapes.push(own);
        self
    }

    /// The point it turns and grows around; the middle of its form without it.
    #[must_use]
    pub fn around(mut self, at: [f32; 2]) -> Self {
        self.part.around = Some(at);
        self
    }

    fn line(mut self, change: impl FnOnce(&mut LineStyle)) -> Self {
        change(&mut self.part.line);
        self
    }

    /// Only this part of its line, in shares of its length: `.trim(0.0, done)` for how far
    /// something is.
    #[must_use]
    pub fn trim(self, from: impl Into<Amount>, to: impl Into<Amount>) -> Self {
        self.line(|own| own.trim = Some([from.into(), to.into()]))
    }

    /// The ends of its line are round.
    #[must_use]
    pub fn round_ends(self) -> Self {
        self.line(|own| own.is_round = true)
    }

    /// So many points of line, so many without.
    #[must_use]
    pub fn dashes(self, line: f32, gap: f32) -> Self {
        self.line(|own| own.dashes = Some([line, gap]))
    }

    /// What a click on it does.
    #[must_use]
    pub fn on_click<T: 'static, M: 'static>(self, reaction: impl Action<T, (), M>) -> Self {
        with(self, (On::Click, Click), reaction)
    }

    /// What a screen reader says for it. Whatever can be clicked needs one.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.part.look.name = name.into();
        self
    }

    /// The words of its tooltip, and its name without one.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.part.look.hint = hint.into();
        self
    }

    /// One of several is picked: a screen reader says so. It looks as before until the area says otherwise:
    /// `.when(Selected, |look| look.edge(2.0, Color::Text))`.
    #[must_use]
    pub fn selected(mut self, is_selected: bool) -> Self {
        self.part.look.is_selected = is_selected;
        self
    }

    /// Cannot be used, and says why.
    #[must_use]
    pub fn disabled(mut self, because: impl Into<String>) -> Self {
        self.part.look.disabled_because = Some(because.into());
        self
    }

    /// The same while `is_so`: `.disabled_if(self.is_busy.get(), t!("busy"))`.
    #[must_use]
    pub fn disabled_if(self, is_so: bool, because: impl Into<String>) -> Self {
        if is_so { self.disabled(because) } else { self }
    }
}

/// How far from a line the pointer still finds it, in points: half of what a finger needs, and
/// what the app's own timeline takes.
const FOUND_WITHIN: f32 = 6.0;

/// Lines and curves, one after the other: `path([0.0, 40.0]).line([20.0, 10.0]).close()`.
#[derive(Clone, Debug)]
pub struct Path(Vec<Step>);

/// Lines and curves that begin here.
pub fn path(from: [f32; 2]) -> Path {
    Path(vec![Step::Start(from)])
}

impl Path {
    fn step(mut self, own: Step) -> Self {
        self.0.push(own);
        self
    }

    #[must_use]
    pub fn line(self, to: [f32; 2]) -> Self {
        self.step(Step::Line(to))
    }

    /// Lines through all of these.
    #[must_use]
    pub fn lines(mut self, points: impl IntoIterator<Item = [f32; 2]>) -> Self {
        self.0.extend(points.into_iter().map(Step::Line));
        self
    }

    /// A curve that is pulled to `by` and ends at `to`.
    #[must_use]
    pub fn bend(self, by: [f32; 2], to: [f32; 2]) -> Self {
        self.step(Step::Bend(by, to))
    }

    /// A curve that leaves towards `first`, comes from `second` and ends at `to`.
    #[must_use]
    pub fn curve(self, first: [f32; 2], second: [f32; 2], to: [f32; 2]) -> Self {
        self.step(Step::Curve(first, second, to))
    }

    /// Goes on from here, without a line.
    #[must_use]
    pub fn start(self, at: [f32; 2]) -> Self {
        self.step(Step::Start(at))
    }

    /// Back to where it began: it is an area then.
    #[must_use]
    pub fn close(self) -> Self {
        self.step(Step::Close)
    }
}
