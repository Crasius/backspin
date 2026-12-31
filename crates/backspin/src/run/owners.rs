//! Whose handler runs: a handler remembers whose view it was made in ([`Owners`]). It runs on the
//! nearest struct it fits, from the component outwards, also after it waited.

use std::any::Any;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use super::with;
use crate::action::Task;
use crate::error::Result;

/// The struct whose view is being drawn or whose handler runs, and those around it. Nobody stands
/// for the add-on itself, which every handler finds.
#[derive(Clone)]
pub(crate) struct Owners(Rc<Owner>);

struct Owner {
    this: Rc<dyn Any>,
    around: Option<Owners>,
}

impl Owners {
    /// `this`, and those around it.
    pub(crate) fn of(this: Rc<dyn Any>, around: Option<Self>) -> Self {
        Self(Rc::new(Owner { this, around }))
    }

    /// The innermost of them.
    pub(super) fn this(&self) -> &dyn Any {
        &*self.0.this
    }
}

/// Those for whom something is made right now.
pub(crate) fn owners() -> Option<Owners> {
    with(|own| own.owners.borrow().clone())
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
