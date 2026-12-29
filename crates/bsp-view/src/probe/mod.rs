//! What a tool asks of a view beside its picture: states put on it from outside ([`Forced`]), and a
//! list of what was drawn ([`Drawn`]).
//!
//! `cargo backspin preview` and `shot` are the ones that ask. A painter knows nothing of it: it is
//! handed to the [`View`] ([`View::watched`]) and all of it happens in the core.
//!
//! **Without one a view pays for a look at an empty `Option`** per node, and nothing is listed.
//!
//! **Bound**: one [`Drawn`] per node and part drawn since the last [`Probe::take`].

mod forced;
mod lines;

use std::cell::{Cell, RefCell};
use std::fmt::{self, Write as _};
use std::rc::Rc;

use backspin_contract::drawing::Color as Hue;
use backspin_contract::view::{Kind, Node, State};

use crate::alive::Entry;
use crate::geometry::{Pos, Rect, Size};
use crate::id::Id;
use crate::kind::{Stands, nature};
use crate::look;
use crate::paint::surface::{Along, Filled, Form, Surface};
use crate::stage::{Paint, Round, Stage};
use crate::view::View;

pub use forced::{Forced, applies};
pub use lines::Line;

/// See the module.
#[derive(Debug, Default)]
pub struct Probe {
    forced: Forced,
    lists: Cell<bool>,
    drawn: RefCell<Vec<Drawn>>,
}

/// A node, or a part of a drawing, as it was drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// Where its author made it ([`Node::source`]); that of the drawing for a part of one.
    pub source: String,
    pub id: Id,
    /// `Button`; the key of a part, or `Part`.
    pub kind: String,
    /// Where it is seen: what is scrolled away or cut is not in it.
    pub rect: Rect,
    /// How large it is by itself.
    pub size: Size,
    /// The room its conditions ask for: how wide what it stands in is, and how high the place.
    pub room: Size,
    pub states: Vec<State>,
    /// Which line of its look counts for each thing its look says.
    pub lines: Vec<Line>,
}

impl Probe {
    pub fn new(forced: Forced) -> Self {
        Self { forced, ..Self::default() }
    }

    /// Whether what is drawn from now on is listed. Nothing is, until this says so.
    pub fn lists(&self, is_on: bool) {
        self.lists.set(is_on);
        if !is_on {
            self.drawn.take();
        }
    }

    /// What was drawn since the last time, from the bottom up: what a pointer is on is the last one
    /// that holds it.
    pub fn take(&self) -> Vec<Drawn> {
        self.drawn.take()
    }

    pub(crate) const fn forced(&self) -> &Forced {
        &self.forced
    }
}

/// The name of a kind, without going through what it holds.
fn kind_name(kind: &Kind) -> String {
    /// Takes the first word and refuses the rest, which ends the formatting.
    struct First(String);
    impl fmt::Write for First {
        fn write_str(&mut self, own: &str) -> fmt::Result {
            let word = own.split(|own: char| !own.is_alphanumeric()).next().unwrap_or_default();
            self.0.push_str(word);
            if word.len() == own.len() { Ok(()) } else { Err(fmt::Error) }
        }
    }
    let mut first = First(String::new());
    let _refused = write!(first, "{kind:?}");
    first.0
}

/// Which of the app's own controls and lines show the hand on a ground of their own; the others
/// show it in a way only the painter knows, and get the ring alone.
const fn has_ground(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Button { .. }
            | Kind::Link { .. }
            | Kind::Menu { .. }
            | Kind::Select { .. }
            | Kind::Item { .. }
    )
}

#[expect(clippy::multiple_inherent_impl, reason = "what a tool asks stands in a file of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// The same view, watched by a tool.
    #[must_use]
    pub fn watched(mut self, by: Option<Rc<Probe>>) -> Self {
        self.probe = by;
        self
    }

    /// Lists `node`, which is about to be drawn: what stands in it is listed after it. Its place in
    /// the list, for [`Self::list_as_drawn`].
    pub(crate) fn list(&self, on: &S::Floor, (node, id): (&Node, Id), rect: Rect) -> Option<usize> {
        self.probe.as_ref().filter(|own| own.lists.get())?;
        let own = (node.source.clone(), kind_name(&node.kind), id);
        self.put_down(on, own, rect)
    }

    /// The same for the entry `at`, a part of a drawing called `key`.
    pub(crate) fn list_part(
        &self,
        on: &S::Floor,
        (at, key): (usize, &str),
        rect: Rect,
    ) -> Option<usize> {
        self.probe.as_ref().filter(|own| own.lists.get())?;
        let Entry { id, source, .. } = self.alive.entry(at)?;
        let name = if key.is_empty() { "Part" } else { key };
        self.put_down(on, (source.to_owned(), name.to_owned(), id), rect)
    }

    fn put_down(
        &self,
        on: &S::Floor,
        (source, kind, id): (String, String, Id),
        rect: Rect,
    ) -> Option<usize> {
        let mut drawn = self.probe.as_ref()?.drawn.borrow_mut();
        drawn.push(Drawn {
            source,
            id,
            kind,
            rect: self.seen_at(rect).cut(self.stage.seen(on)),
            size: rect.size(),
            room: Size::new(self.given.width, self.alive.world.place.y),
            states: Vec::new(),
            lines: Vec::new(),
        });
        Some(drawn.len() - 1)
    }

    /// Adds what is known once it is drawn: its states, and what its look came to.
    pub(crate) fn list_as_drawn(&self, listed: Option<usize>, entry: Option<usize>, node: &Node) {
        let is_so = |state: State| match entry {
            Some(at) => self.is(at, state),
            None => node.is_by_itself(state) == Some(true),
        };
        let lines = || entry.map(|at| self.lines_of(at)).unwrap_or_default();
        self.finish_listing(listed, is_so, lines);
    }

    /// The same for the entry `at`, a part of a drawing.
    pub(crate) fn list_part_as_drawn(&self, listed: Option<usize>, at: usize) {
        self.finish_listing(listed, |state| self.is(at, state), || self.lines_of(at));
    }

    fn finish_listing(
        &self,
        listed: Option<usize>,
        is_so: impl Fn(State) -> bool,
        lines: impl FnOnce() -> Vec<Line>,
    ) {
        let (Some(listed), Some(probe)) = (listed, &self.probe) else { return };
        let states = State::ALL.into_iter().filter(|own| is_so(*own)).collect();
        let lines = lines();
        if let Some(own) = probe.drawn.borrow_mut().get_mut(listed) {
            (own.states, own.lines) = (states, lines);
        }
    }

    fn lines_of(&self, at: usize) -> Vec<Line> {
        let Some(entry) = self.alive.entry(at) else { return Vec::new() };
        self.alive.ask(at, self.given.width, |eyes| lines::of(entry.what.look(), eyes))
    }

    /// The states a hand puts a node in are the painter's to show where the node says nothing
    /// itself. One that a tool put it in the painter knows nothing of, so it is laid over here, in
    /// the theme's own colours.
    pub(crate) fn show_forced(
        &mut self,
        on: &mut S::Floor,
        (node, at): (&Node, usize),
        rect: Rect,
        says_itself: bool,
    ) {
        if self.probe.as_ref().is_none_or(|own| own.forced.is_none()) {
            return;
        }
        let is_plate = !matches!(nature(node).stands, Stands::Control | Stands::Line);
        let is_forced = |state| self.alive.is_forced(at, state);
        let hue = match (is_forced(State::Pressed), is_forced(State::Hover)) {
            _ if says_itself || !(is_plate || has_ground(&node.kind)) => None,
            (true, _) => Some(Hue::PRESSED),
            (false, true) => Some(Hue::HOVER),
            (false, false) => None,
        };
        let has_ring = is_forced(State::FocusSeen);
        let corners = |more: f32| [Round::Control.radius() + more; 4];
        if let Some(hue) = hue {
            let form = Form::Rect { rect, corners: corners(0.0) };
            let fills = vec![Filled::Color(self.stage.color(hue))];
            let ground = Surface { form, around: rect, fills, line: None, shade: 0.0 };
            self.stage.paint(on, Paint::Surface(&ground));
        }
        if has_ring {
            let out = 2.0 * look::RING;
            let step = Pos::new(out, out);
            let around = Rect::new(
                Pos::new(rect.min.x - step.x, rect.min.y - step.y),
                Pos::new(rect.max.x + step.x, rect.max.y + step.y),
            );
            let form = Form::Rect { rect: around, corners: corners(out) };
            let color = self.stage.color(Hue::Tone(backspin_contract::view::Tone::Accent));
            let line = Some(Along::Sides { width: [look::RING; 4], color });
            let ring = Surface { form, around, fills: Vec::new(), line, shade: 0.0 };
            self.stage.paint(on, Paint::Surface(&ring));
        }
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::TextStyle;

    use super::*;

    #[test]
    fn a_kind_is_called_by_its_name_alone() {
        let names = [
            (Kind::Row, "Row"),
            (Kind::text("Button { }", TextStyle::Label), "Text"),
            (Kind::Progress(Some(0.5)), "Progress"),
        ];
        for (kind, name) in names {
            assert_eq!(kind_name(&kind), name);
        }
    }
}
