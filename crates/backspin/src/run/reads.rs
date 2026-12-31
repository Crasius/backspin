//! Which view read what, so a change draws anew whoever showed it. What a view read is the view's: it is
//! collected anew each time it is drawn and goes with it. A change finds its readers without a look at
//! everybody else, for thousands of [`Memo`](crate::Memo)s can read one value.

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
    Addons,
}

#[derive(Default)]
pub(super) struct Reads {
    /// What the view that is being drawn has read so far.
    now: BTreeSet<Source>,
    /// What each has read, and the same the other way round.
    all: BTreeMap<ViewId, BTreeSet<Source>>,
    readers: BTreeMap<Source, BTreeSet<ViewId>>,
}

impl Reads {
    /// `view` has read this, and nothing of what it read before.
    fn put(&mut self, view: ViewId, read: BTreeSet<Source>) {
        let before = self.all.remove(&view).unwrap_or_default();
        for source in read.difference(&before) {
            self.readers.entry(source.clone()).or_default().insert(view);
        }
        for source in before.difference(&read) {
            self.reads_no_more(view, source);
        }
        self.all.insert(view, read);
    }

    /// `view` is gone.
    pub(super) fn forget(&mut self, view: ViewId) {
        for source in self.all.remove(&view).unwrap_or_default() {
            self.reads_no_more(view, &source);
        }
    }

    fn reads_no_more(&mut self, view: ViewId, source: &Source) {
        if let Some(readers) = self.readers.get_mut(source) {
            readers.remove(&view);
            if readers.is_empty() {
                self.readers.remove(source);
            }
        }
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
        reads.put(view, read);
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
    redraw(with(|own| own.reads.borrow().readers.get(source).cloned()).unwrap_or_default());
}

/// How many views and memos are known to have read something, and how many things they have read.
#[cfg(test)]
pub(crate) fn readers() -> (usize, usize) {
    with(|own| {
        let reads = own.reads.borrow();
        (reads.all.len(), reads.readers.len())
    })
}
