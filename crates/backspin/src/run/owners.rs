//! Whose handler runs: a handler remembers whose view it was made in ([`Owners`]). It runs on the
//! nearest struct it fits, from the component outwards, also after it waited.

use std::any::Any;
use std::cell::RefCell;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use super::{cancel, is_at_work, with};
use crate::action::Task;
use crate::error::Result;

/// The struct whose view is being drawn or whose handler runs, and those around it. Nobody stands
/// for the add-on itself, which every handler finds.
#[derive(Clone)]
pub(crate) struct Owners(Rc<Owner>);

struct Owner {
    this: Rc<dyn Any>,
    around: Option<Owners>,
    ends: EndsWith,
}

/// The work that ends when a component or a sheet is not shown any more; nothing once it is not.
/// **Bound**: what is at work at a time.
#[derive(Clone)]
pub(super) struct EndsWith(Rc<RefCell<Option<Vec<u64>>>>);

impl Default for EndsWith {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Some(Vec::new()))))
    }
}

impl EndsWith {
    fn add(&self, task: u64) {
        let is_shown = self.0.borrow_mut().as_mut().map(|all| {
            all.retain(|own| is_at_work(*own));
            all.push(task);
        });
        if is_shown.is_none() {
            cancel(task);
        }
    }

    /// It is not shown any more.
    pub(super) fn end(&self) {
        self.0.take().into_iter().flatten().for_each(cancel);
    }
}

impl Owners {
    /// `this`, with nobody around it.
    pub(crate) fn of(this: Rc<dyn Any>) -> Self {
        Self::among(this, None, EndsWith::default())
    }

    /// The same for one that stood there before, with the work that ends with it.
    pub(super) fn among(this: Rc<dyn Any>, around: Option<Self>, ends: EndsWith) -> Self {
        Self(Rc::new(Owner { this, around, ends }))
    }

    /// The innermost of them.
    pub(super) fn this(&self) -> &dyn Any {
        &*self.0.this
    }

    /// The innermost of them is not shown any more.
    pub(super) fn end(&self) {
        self.0.ends.end();
    }
}

/// Those for whom something is made right now.
pub(crate) fn owners() -> Option<Owners> {
    with(|own| own.owners.borrow().clone())
}

/// `task` ends with the innermost of them; whether there is one.
pub(crate) fn ends_with_owner(task: u64) -> bool {
    owners().map(|Owners(owner)| owner.ends.add(task)).is_some()
}

/// Runs `work` for `owners`.
pub(crate) fn owned<R>(owners: Option<Owners>, work: impl FnOnce() -> R) -> R {
    let before = with(|own| own.owners.replace(owners));
    let result = work();
    with(|own| own.owners.replace(before));
    result
}

/// The nearest `T` of those for whom something runs.
pub(crate) fn nearest<T: 'static>() -> Option<Rc<T>> {
    let all = owners();
    let mut each = std::iter::successors(all.as_ref(), |Owners(owner)| owner.around.as_ref());
    each.find_map(|Owners(owner)| Rc::clone(&owner.this).downcast().ok())
}

/// Work that goes on for its own `owners`, whoever polls it.
pub(crate) struct Owned {
    pub(crate) owners: Option<Owners>,
    pub(crate) task: Task,
}

impl Future for Owned {
    type Output = Result;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Result> {
        let Self { owners, task } = self.get_mut();
        owned(owners.clone(), || task.as_mut().poll(context))
    }
}
