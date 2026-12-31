//! The drawings of a layer over a clip that plays ([`Roll`]): all it takes to draw the layer with the picture
//! while the page stands still.
//!
//! - **The page fills it** whenever it is drawn: with the stretches of drawings that have come
//!   ([`Roll::take`], `crate::frames`), with the place and the colours of the layer, and with the letters of
//!   all the words in them, which only a pass of the page can lay out ([`Roll::stand`]).
//! - **Whoever shows the pictures takes from it** what belongs to the one on the screen ([`Roll::part`]). A
//!   drawing is laid out when it is first shown, and not again as long as those after it are the same.
//! - **It changes only at certain times** ([`Roll::changes`]). An add-on draws every frame, a key goes down a
//!   few times a second: between two of these times nobody has to draw the layer again.
//! - **A drawing that has not come** leaves the last one standing, as on a page that is drawn, and has the
//!   page drawn once, which asks for it: after a jump, or when the add-on is slow.
//! - **An empty drawing** is a layer that is not there, for the pointer too. So the page is drawn where that
//!   changes ([`Roll::turns`]), and where it may: at the first drawing after some that have not come.
//! - **The page goes on where it stopped** ([`Roll::now`]): it was drawn up to a second ago, and what shows by
//!   now is another drawing.
//! - **Not every layer can** ([`Roll::needs_page`]): what only a pass of the page paints, an icon or a picture,
//!   needs one with every picture of the clip.
//! - **Bound**: the stretches the page asked for last, and one drawing laid out. Nothing while the clip stands.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use backspin_contract::drawing::Drawing;
use backspin_contract::place::Content;
use bsp_model::time::TimeSpan;
use egui::{Context, Painter, Rect, Shape};
use ui_theme::theme::{self, Palette};
use ui_view::drawing::{Laid, Letters, needs_page};

use crate::frames::Moment;

/// What of a layer belongs to a picture of the clip, by that picture's time, each with the rectangle it is
/// cut at.
pub type Shapes = Box<dyn Fn(TimeSpan) -> Vec<(Rect, Shape)> + Send + Sync>;
/// Paints a layer, cut at a rectangle, that goes on with the pictures of a clip that plays while the page
/// stands still.
pub type Plays = Box<dyn Fn(&Painter, Rect, Shapes)>;

/// One drawing of an answer.
type Shown = (Arc<Content>, usize);

/// The stretch of drawings whose first is the clip's frame of this number.
pub(crate) type Come = (u64, Arc<Content>);

/// The drawings of a layer (module doc).
#[derive(Default)]
pub(crate) struct Roll {
    held: Arc<Mutex<Held>>,
    /// It has a drawing that only a pass of the page can paint.
    pub(crate) needs_page: bool,
    /// The clip's times from which on another drawing shows, in order.
    pub(crate) changes: Vec<TimeSpan>,
    /// Those of them from which on the layer is there or gone.
    pub(crate) turns: Vec<TimeSpan>,
}

/// How a layer stands on the page.
struct Stands {
    moment: Moment,
    rect: Rect,
    per_point: f32,
    palette: Palette,
    letters: Letters,
}

#[derive(Default)]
struct Held {
    stretches: Vec<Stretch>,
    stands: Option<Stands>,
    /// The drawing on the screen.
    shown: Option<Shown>,
    /// The same laid out, unless the layer stands another way since.
    laid: Option<Laid>,
    /// The frame the page was drawn for in vain.
    missed: Option<u64>,
}

/// Drawings that have come (module doc).
struct Stretch {
    first: u64,
    content: Arc<Content>,
    /// For each drawing the first of those before it that are all the same.
    alike: Vec<usize>,
    needs_page: bool,
}

fn drawings(content: &Content) -> &[Drawing] {
    if let Content::Frames(own) = content { own } else { &[] }
}

impl Stretch {
    fn new((first, content): Come) -> Self {
        let all = drawings(&content);
        let mut alike: Vec<usize> = Vec::with_capacity(all.len());
        for (index, own) in all.iter().enumerate() {
            let before = alike.last().copied().filter(|before| all.get(*before) == Some(own));
            alike.push(before.unwrap_or(index));
        }
        let needs_page = all.iter().any(needs_page);
        Self { first, content, alike, needs_page }
    }

    /// Its drawings that differ from the one before them, with the numbers of their frames.
    fn each(&self) -> impl Iterator<Item = (u64, &Drawing)> {
        let all = (self.first..).zip(drawings(&self.content)).zip(self.alike.iter().enumerate());
        all.filter(|(_, (index, alike))| index == *alike).map(|(own, _)| own)
    }

    /// The number of the frame after its last.
    fn end(&self) -> u64 {
        self.first + u64::try_from(self.alike.len()).unwrap_or(0)
    }

    fn at(&self, number: u64) -> Option<Shown> {
        let index = usize::try_from(number.checked_sub(self.first)?).ok()?;
        Some((Arc::clone(&self.content), *self.alike.get(index)?))
    }
}

impl Roll {
    /// Takes all that has `come` of the drawings around `moment`, in place of what it had.
    pub(crate) fn take(&mut self, come: Vec<Come>, moment: &Moment) {
        let mut held = lock(&self.held);
        let mut before = std::mem::take(&mut held.stretches);
        let mut stretches: Vec<Stretch> = come
            .into_iter()
            .map(|own| {
                let is_same =
                    |old: &Stretch| old.first == own.0 && Arc::ptr_eq(&old.content, &own.1);
                let known = before.iter().position(is_same).map(|at| before.swap_remove(at));
                known.unwrap_or_else(|| Stretch::new(own))
            })
            .collect();
        stretches.sort_unstable_by_key(|own| own.first);
        held.stretches = stretches;
        self.needs_page = held.stretches.iter().any(|own| own.needs_page);
        (self.changes, self.turns) = changes(&held.stretches, moment);
    }

    /// What shows at `moment`: its drawing, else the one on the screen.
    pub(crate) fn now(&self, moment: &Moment) -> Option<Shown> {
        let (held, number) = (lock(&self.held), moment.frame_at(moment.at));
        held.at(number).or_else(|| held.shown.clone())
    }

    /// Has the layer stand at `rect` of the page of `painter`, over a clip at `moment`; `last` is the drawing
    /// the page would paint. Whether it can go on without the page.
    pub(crate) fn stand(
        &self,
        painter: &Painter,
        (rect, moment): (Rect, Moment),
        last: Option<Shown>,
    ) -> bool {
        let mut held = lock(&self.held);
        held.shown = last;
        if self.needs_page || held.stretches.is_empty() {
            return false;
        }
        let mut letters = Letters::default();
        let width = rect.width();
        let standing = held.shown.as_ref().and_then(|(own, index)| drawings(own).get(*index));
        letters.add(painter, width, standing);
        for own in &held.stretches {
            letters.add(painter, width, own.each().map(|(_, drawing)| drawing));
        }
        let (per_point, palette) = (painter.pixels_per_point(), theme::on_picture(painter.ctx()));
        held.stands = Some(Stands { moment, rect, per_point, palette, letters });
        held.laid = None;
        true
    }

    /// Lets go of everything: the page paints the layer itself.
    pub(crate) fn rest(&mut self) {
        *lock(&self.held) = Held::default();
        self.changes.clear();
        self.turns.clear();
    }

    /// The layer as it goes on by itself (module doc).
    pub(crate) fn part(&self, ctx: &Context) -> Shapes {
        let (held, ctx) = (Arc::clone(&self.held), ctx.clone());
        Box::new(move |at| lock(&held).shapes(at, &ctx))
    }
}

/// When the drawings of `stretches` change, and when the layer comes or goes with it.
fn changes(stretches: &[Stretch], moment: &Moment) -> (Vec<TimeSpan>, Vec<TimeSpan>) {
    let (mut changes, mut turns) = (Vec::new(), Vec::new());
    let mut before: Option<(u64, &Drawing)> = None;
    for stretch in stretches {
        for (number, own) in stretch.each() {
            // The one before a stretch is only known when that one came too.
            let known = before.filter(|(end, _)| number > stretch.first || *end == number);
            if known.is_none_or(|(_, before)| before != own) {
                changes.push(moment.steps.begins(number));
            }
            let is_other =
                |(_, before): (_, &Drawing)| before.shapes.is_empty() != own.shapes.is_empty();
            if known.is_none_or(is_other) {
                turns.push(moment.steps.begins(number));
            }
            before = Some((stretch.end(), own));
        }
    }
    (changes, turns)
}

impl Held {
    fn at(&self, number: u64) -> Option<Shown> {
        self.stretches.iter().find_map(|own| own.at(number))
    }

    fn shapes(&mut self, at: TimeSpan, ctx: &Context) -> Vec<(Rect, Shape)> {
        // For a request at once egui draws two frames.
        const ONE_FRAME: Duration = Duration::from_nanos(1);
        let Some(stands) = &self.stands else { return Vec::new() };
        let number = stands.moment.frame_at(at);
        let now = self.at(number);
        if now.is_some() {
            self.missed = None;
        } else if self.missed.replace(number).is_none() {
            ctx.request_repaint_after(ONE_FRAME);
        }
        if let Some(now) = now.filter(|now| !self.shown.as_ref().is_some_and(|own| is(own, now))) {
            (self.shown, self.laid) = (Some(now), None);
        }
        if self.laid.is_none() {
            let shown = self.shown.as_ref();
            let drawing = shown.and_then(|(content, index)| drawings(content).get(*index));
            let place = (stands.rect, stands.per_point);
            self.laid =
                drawing.and_then(|own| Laid::of(&stands.letters, place, own, &stands.palette));
        }
        self.laid.as_ref().map(Laid::shapes).unwrap_or_default()
    }
}

fn is((content, index): &Shown, (other, at): &Shown) -> bool {
    Arc::ptr_eq(content, other) && index == at
}

fn lock(held: &Mutex<Held>) -> MutexGuard<'_, Held> {
    // Whoever panicked inside left drawings; the next pass fills it anew.
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "roll_tests.rs"]
mod tests;
