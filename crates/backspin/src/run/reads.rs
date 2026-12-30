//! Which view read what, so a change draws anew whoever showed it. What a view read is the view's: it is
//! collected anew each time it is drawn and goes with it.

use std::collections::{BTreeMap, BTreeSet};

use backspin_contract::message::ViewId;

use super::{redraw, with};

/// Something a view can read.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    /// A value of the add-on, by a number of its own.
    Value(u64),
    /// One of a [`SavedMap`](crate::SavedMap), by its name on the disk.
    Saved(String),
    Clips,
    Settings,
    Running,
    Words,
    Storage,
    Day,
    Guests,
}

#[derive(Default)]
pub(super) struct Reads {
    /// What the view that is being drawn has read so far.
    now: BTreeSet<Source>,
    all: BTreeMap<ViewId, BTreeSet<Source>>,
}

impl Reads {
    /// `view` is gone.
    pub(super) fn forget(&mut self, view: ViewId) {
        self.all.remove(&view);
    }
}

/// What was read for the one around it, while something is drawn or worked out.
#[must_use = "`end` takes it"]
pub(super) struct Before(BTreeSet<Source>);

pub(super) fn begin() -> Before {
    Before(with(|own| std::mem::take(&mut own.reads.borrow_mut().now)))
}

/// `view` has read everything since `begin`.
pub(super) fn end(view: ViewId, Before(before): Before) {
    with(|own| {
        let mut reads = own.reads.borrow_mut();
        let read = std::mem::replace(&mut reads.now, before);
        reads.all.insert(view, read);
    });
}

pub(super) fn forget(view: ViewId) {
    with(|own| own.reads.borrow_mut().forget(view));
}

/// Whoever is drawn right now is drawn again when `source` changes.
pub(crate) fn reads(source: Source) {
    with(|own| {
        if own.drawing.get().is_some() {
            own.reads.borrow_mut().now.insert(source);
        }
    });
}

/// Has everybody drawn again who read `source`.
pub(crate) fn changed(source: &Source) {
    let readers: Vec<ViewId> = with(|own| {
        let reads = own.reads.borrow();
        let all = reads.all.iter().filter(|(_, read)| read.contains(source));
        all.map(|(view, _)| *view).collect()
    });
    redraw(readers);
}

/// How many views and memos are known to have read something.
#[cfg(test)]
pub(crate) fn readers() -> usize {
    with(|own| own.reads.borrow().all.len())
}
