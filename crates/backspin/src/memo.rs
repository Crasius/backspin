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
///     self.counts.get(|| Counts::of(&self.all.get(), &clips::find().all()))
/// }
/// ```
///
/// **Bound**: it holds one value.
pub struct Memo<T>(Rc<Kept<T>>);

struct Kept<T> {
    value: RefCell<Option<Rc<T>>>,
    /// The name its work reads under, once it has one.
    id: Cell<Option<ViewId>>,
    readers: Readers,
}

impl<T: 'static> Memo<T> {
    /// The value, by `work` when there is none that still holds.
    pub fn get(&self, work: impl FnOnce() -> T) -> Rc<T> {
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

impl<T> Forgets for Kept<T> {
    fn forget(&self) {
        self.value.take();
        self.readers.tell();
    }
}

impl<T> Default for Memo<T> {
    fn default() -> Self {
        let (value, id, readers) = (RefCell::default(), Cell::default(), Readers::default());
        Self(Rc::new(Kept { value, id, readers }))
    }
}

/// The same value, not a copy of it.
impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}
