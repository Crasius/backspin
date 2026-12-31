//! While something is carried, a view is laid out as it will be once the hand lets go.
//!
//! Over the edge of a node with an order ([`super::landing`]) the place there opens: the parts of
//! what it stands in are handed out in the order they would have then ([`View::children`]), with
//! what is carried among them. So a column, a row, a wrap and a grid all make room without knowing
//! of it, in the widths and heights the real thing will have, and what the user lets go of stays
//! where it is until the add-on has answered.
//!
//! - **The neighbours glide** from where they stood to where they stand now ([`View::glides`]), in
//!   paint alone: a pointer finds them where they go.
//! - **What was let go of waits** for the next answer of the add-on, at most [`PATIENCE`]. One that
//!   says no has it glide back.
//! - Something that cannot be taken out of its place (it comes from another view, or stands in a
//!   list of the app's own lines) opens none; the painter marks the place with a line.
//!
//! **Bound**: a place for each node drawn while something is carried, forgotten soon after.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use backspin_contract::view::{Curve, Ease, Kind, Look, Node, Spot, eased};

use super::drops::{Among, Carried};
use super::landing::{Goes, Offers};
use crate::geometry::Rect;
use crate::id::Id;
use crate::kind::column::is_settings_card;
use crate::stage::Stage;
use crate::view::{View, children};

/// How long the neighbours take to make room.
const GLIDE: Ease = Ease { ms: 160, curve: Curve::Out };
/// How long after letting go the add-on has to answer, in seconds.
const PATIENCE: f64 = 0.4;

/// A view while something is carried, and until all of it stands again.
#[derive(Debug, Default)]
pub(crate) struct Drag<'d> {
    /// What the hand carries; `None` once it let go.
    pub held: Option<Arc<Carried>>,
    /// Where it went in the last frame.
    pub goes: Option<Goes>,
    pub offers: Offers<'d>,
    /// The nodes it stands for, in the order they are put down in. Empty when one of them cannot
    /// be taken out of its place.
    carried: Vec<(&'d Node, Id)>,
    /// Where they are put: in which node, and where beside which of its parts.
    into: Option<(Id, Id, Spot)>,
    kept: Arc<Mutex<Kept>>,
}

/// What of it outlives a frame.
#[derive(Debug, Default)]
struct Kept {
    held: Option<Arc<Carried>>,
    goes: Option<Goes>,
    /// [`View::answers`] when the hand let go, and when that was.
    let_go: Option<(u64, f64)>,
    stood: HashMap<Id, Stood>,
    /// When all of it stands.
    ends: f64,
}

/// Where a node stands in what it is in, and how far it still is from there.
#[derive(Clone, Copy, Debug)]
struct Stood {
    at: [f32; 2],
    by: [f32; 2],
    since: f64,
}

impl Kept {
    /// What is carried in this frame; whether anything still goes on.
    fn follow(&mut self, held: Option<Arc<Carried>>, answers: u64, now: f64) -> bool {
        let waits = |(before, at): (u64, f64)| before == answers && now < at + PATIENCE;
        if held.is_some() {
            if self.held != held {
                self.goes = None;
            }
            (self.held, self.let_go) = (held, None);
        } else if !self.let_go.is_some_and(waits) {
            (self.held, self.goes, self.let_go) = (None, None, None);
        }
        if self.held.is_some() {
            self.ends = now + 2.0 * f64::from(GLIDE.ms) / 1000.0;
        }
        now < self.ends
    }
}

/// Whether the core lays out the parts of `node` in an order.
pub(crate) fn makes_room(node: &Node) -> bool {
    match node.kind {
        Kind::Row
        | Kind::Column
        | Kind::Wrap
        | Kind::Grid { .. }
        | Kind::Table
        | Kind::Scroll
        | Kind::Surface
        | Kind::Section { .. } => true,
        Kind::Card => !is_settings_card(node),
        _ => false,
    }
}

impl<'d> Drag<'d> {
    /// Finds what is carried and where it goes among the parts of `node`; whether all of it can be
    /// taken out.
    fn find(&mut self, held: &Carried, node: &'d Node, id: Id) -> bool {
        let can = makes_room(node);
        children(node, id).all(|(child, id_of_it)| {
            if child.look.drags.as_deref().is_some_and(|own| held.holds(own)) {
                self.carried.push((child, id_of_it));
                // The app's own lines stay where they are.
                return can && !matches!(child.kind, Kind::Item { .. });
            }
            if let Some(goes) = self.goes.filter(|own| own.is_open && own.to == id_of_it) {
                self.into = Some((id, id_of_it, goes.spot));
            }
            self.find(held, child, id_of_it)
        })
    }

    /// Finds them in the whole tree, and in which order they are put down.
    fn begin(&mut self, held: &Carried, root: &'d Node, id: Id) {
        let Carried::Item { item, others, .. } = held else { return };
        if !self.find(held, root, id) {
            (self.carried, self.into) = (Vec::new(), None);
        }
        self.carried.sort_by_key(|(node, _)| {
            let own = node.look.drags.as_deref().unwrap_or_default();
            let after = others.iter().position(|other| other == own);
            if own == item { 0 } else { after.map_or(usize::MAX, |at| at + 1) }
        });
    }

    /// The parts of the node `of`, as they stand once the hand let go.
    pub fn order(&self, of: Id, all: &mut Vec<(&'d Node, Id)>) {
        let Some((into, beside, spot)) = self.into else { return };
        all.retain(|(_, id)| !self.is_carried(*id));
        if into != of {
            return;
        }
        let Some(at) = all.iter().position(|(_, id)| *id == beside) else { return };
        let at = at + usize::from(spot == Spot::After);
        all.splice(at..at, self.carried.iter().copied());
    }

    fn is_carried(&self, id: Id) -> bool {
        self.carried.iter().any(|own| own.1 == id)
    }

    /// Whether what is carried can be shown where it goes.
    pub const fn can_open(&self) -> bool {
        !self.carried.is_empty()
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where it goes, for the next frame; `let_go` as [`View::waits`] says it.
    pub fn will_go(&self, goes: Option<Goes>, let_go: Option<(u64, f64)>) {
        let mut kept = self.kept();
        (kept.goes, kept.let_go) = (goes, let_go);
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "what the hands do stands in files of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// Before anything is asked of the tree of `root`: what is carried, and where it goes.
    pub(crate) fn look_ahead(&mut self, on: &S::Floor, root: &'d Node, id: Id) {
        let own = id.with("drag");
        let before = self.stage.recall::<Arc<Mutex<Kept>>>(on, own);
        let held = self.stage.carried(on);
        self.drag = None;
        if before.is_none() && held.is_none() {
            return;
        }
        let is_new = before.is_none();
        let kept = before.unwrap_or_default();
        let (goes_on, goes, stands_for) = {
            let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            let goes_on = kept.follow(held.clone(), self.answers, self.alive.world.now);
            (goes_on, kept.goes, kept.held.clone())
        };
        if !goes_on {
            self.stage.keep::<Arc<Mutex<Kept>>>(on, own, None);
            return;
        }
        if is_new {
            self.stage.keep(on, own, Some(Arc::clone(&kept)));
        }
        let mut drag = Drag { held, goes, kept, ..Drag::default() };
        if let Some(held) = stands_for {
            drag.begin(&held, root, id);
        }
        self.drag = Some(Box::new(drag));
    }

    /// How far the node `id` is seen from `rect`, its place in this frame, while it glides there.
    pub(crate) fn glides(
        &mut self,
        on: &S::Floor,
        id: Id,
        rect: Rect,
        stands: Among,
    ) -> Option<[f32; 2]> {
        let drag = self.drag.as_deref().filter(|_| stands.beside.is_open)?;
        let now = self.alive.world.now;
        let at = [rect.min.x - stands.from.x, rect.min.y - stands.from.y];
        let there = Stood { at, by: [0.0; 2], since: now };
        let mut kept = drag.kept();
        let own = kept.stood.entry(id).or_insert(there);
        if drag.is_carried(id) || self.alive.world.is_still {
            // The user has it in the hand already.
            *own = there;
            return None;
        }
        let left = 1.0 - eased(GLIDE, now - own.since).0;
        let mut by = own.by.map(|by| by * left);
        if own.at.map(f32::to_bits) != at.map(f32::to_bits) {
            by = [by[0] + own.at[0] - at[0], by[1] + own.at[1] - at[1]];
            *own = Stood { by, ..there };
        }
        drop(kept);
        if by.iter().all(|by| by.abs() < 0.1) {
            return None;
        }
        self.stage.again(on, 0.0);
        Some(by)
    }

    /// Whether the hand carries `node`, by itself or with others.
    pub fn is_carried(&self, node: &Node) -> bool {
        self.carries(&node.look)
    }

    /// The same for who looks like this.
    pub(super) fn carries(&self, look: &Look) -> bool {
        let held = self.drag.as_deref().and_then(|own| own.held.as_deref());
        look.drags.as_deref().is_some_and(|own| held.is_some_and(|held| held.holds(own)))
    }

    /// What is under the pointer in place of what the hand took, where that says so
    /// ([`Look::drags_as`]), for the painter to draw there when all
    /// of the view is drawn.
    pub fn in_hand(&self) -> Option<(&'d Node, Id)> {
        let held = self.drag.as_deref()?.held.as_deref()?;
        let Carried::Item { item, .. } = held else { return None };
        self.alive.held_as(item)
    }

    /// The hand lets go of something in this frame, and the add-on is told.
    pub(super) fn waits(&mut self, on: &S::Floor) -> (u64, f64) {
        self.stage.again(on, PATIENCE);
        (self.answers, self.alive.world.now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_let_go_of_waits_for_the_answer_and_not_for_ever() {
        let held = || {
            let (addon, item) = ("a".to_owned(), "one".to_owned());
            Some(Arc::new(Carried::Item { addon, item, others: Vec::new() }))
        };
        let mut kept = Kept::default();
        assert!(!kept.follow(None, 1, 5.0), "nothing goes on");
        assert!(kept.follow(held(), 1, 5.0));
        kept.let_go = Some((1, 5.0));
        assert!(kept.follow(None, 1, 5.1) && kept.held.is_some(), "no answer yet");
        assert!(kept.follow(None, 2, 5.2) && kept.held.is_none(), "it has answered");
        assert!(!kept.follow(None, 2, 6.0), "all of it stands");
        assert!(kept.follow(held(), 2, 7.0));
        kept.let_go = Some((2, 7.0));
        assert!(!kept.follow(None, 2, 7.5) && kept.held.is_none(), "it never answered");
    }
}
