//! [`Memo`]: what is worked out of other values, once for everything that reads it.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use backspin_contract::message::ViewId;

use crate::run::{self, Forgets};
use crate::state::Readers;

/// Something that takes work to find out, for several views at once: what is in every list, over
/// the whole library. It is worked out when it is first read and kept until one of the values it
/// was made from changes, like a view: a [`State`](crate::State), a [`Saved`](crate::Saved), the
/// clips, the settings, the language, the day. Then the views that read it are drawn again.
///
/// ```ignore
/// #[derive(Default)]
/// struct Shelves { all: Saved<Vec<Shelf>>, counts: Memo<Counts> }
///
/// fn counts(&self) -> Rc<Counts> {
///     self.counts.get(|| Counts::of(&self.all.get(), &clips::every()))
/// }
/// ```
///
/// In a [`component`](crate::component) it is remembered as a `State` is. An input is no such value:
/// what is worked out from one stays when whoever uses the component gives another. Say then which
/// one it is about, `Summary::new(played).id(id)`, or take a [`Binding`](crate::component::Binding).
///
/// A view can be kept in it too, but no [`list`](crate::view::list) by itself, which would stay at its
/// first rows: keep a component that makes the list. Of a component that is gone it keeps nothing.
///
/// **Bound**: it holds one value.
pub struct Memo<T>(Rc<Kept<T>>);

struct Kept<T> {
    value: RefCell<Option<Rc<T>>>,
    /// The name its work reads under, once it has one.
    id: Cell<Option<ViewId>>,
    readers: Readers,
    /// The component it belonged to is gone ([`Memo::retire`]).
    is_retired: Cell<bool>,
}

impl<T: 'static> Memo<T> {
    /// The value, by `work` when there is none that still holds.
    pub fn get(&self, work: impl FnOnce() -> T) -> Rc<T> {
        if self.0.is_retired.get() {
            return Rc::new(work());
        }
        self.0.readers.add();
        if let Some(value) = self.0.value.borrow().clone() {
            return value;
        }
        let own: Weak<Kept<T>> = Rc::downgrade(&self.0);
        let (id, value) = run::work_out(self.0.id.get(), own, work);
        let value = Rc::new(value);
        self.0.id.set(Some(id));
        self.0.value.replace(Some(Rc::clone(&value)));
        value
    }
}

impl<T> Memo<T> {
    /// The component it belongs to is gone. A handler that is still on its way can read it, and gets what
    /// it asks for, but nothing is kept any more: that could hold the component.
    #[doc(hidden)]
    pub fn retire(&self) {
        self.0.is_retired.set(true);
        let value = self.0.value.take();
        self.0.forget_id();
        drop(value);
    }
}

impl<T> Kept<T> {
    /// Nothing it was made from tells it any more.
    fn forget_id(&self) {
        if let Some(id) = self.id.get() {
            run::forget_memo(id);
        }
    }
}

impl<T> Forgets for Kept<T> {
    fn forget(&self) {
        self.value.take();
        self.readers.tell();
    }
}

impl<T> Drop for Kept<T> {
    fn drop(&mut self) {
        self.forget_id();
    }
}

impl<T> Default for Memo<T> {
    fn default() -> Self {
        let (value, id, readers) = (RefCell::default(), Cell::default(), Readers::default());
        Self(Rc::new(Kept { value, id, readers, is_retired: Cell::new(false) }))
    }
}

/// The same value, not a copy of it.
impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}
