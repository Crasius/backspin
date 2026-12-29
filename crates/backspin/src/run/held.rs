//! What the runtime holds for a view and for the add-on between two turns: the rows a list is asked
//! for, the open sheets and the instances made once.

use std::any::TypeId;
use std::rc::Rc;

use backspin_contract::message::Level;
use backspin_contract::op::FaultKind;
use backspin_contract::view::Value;

use super::{drawing, failed, log, redraw, with};
use crate::action::Handler;
use crate::error::Error;
use crate::services::app;
use crate::sheet::OpenSheet;

/// Whether a view is being drawn, which may only read; then `what` it did instead is said to the
/// developer and must not happen.
pub(crate) fn only_reads(what: &str) -> bool {
    let Some(view) = drawing() else { return false };
    let name = with(|own| {
        let views = own.views.borrow();
        let live = views.get(&view)?;
        Some(if live.method.is_empty() { &live.name } else { &live.method }.clone())
    });
    let name = name.unwrap_or_default();
    log(
        Level::Error,
        format!("`{name}` {what} while it was being drawn. A view only reads: do it in a handler."),
    );
    true
}

/// The rows a list is asked for; the first ones until the app said.
pub(crate) fn rows_of(key: &str) -> (u32, u32) {
    const FIRST: (u32, u32) = (0, 40);
    let Some(view) = drawing() else { return FIRST };
    with(|own| own.views.borrow().get(&view)?.rows.get(key).copied()).unwrap_or(FIRST)
}

/// A handler that takes the rows the app wants of the list `key`.
pub(crate) fn rows_handler(key: String) -> Handler {
    let view = drawing();
    Rc::new(move |_, value| {
        if let (Some(view), Value::Range { first, count }) = (view, value) {
            with(|own| {
                if let Some(live) = own.views.borrow_mut().get_mut(&view) {
                    live.rows.insert(key.clone(), (first, count));
                }
            });
            redraw([view]);
        }
        None
    })
}

/// Says that the order `what`, which nothing waited for, did not work. A value that was not kept is
/// a warning: what the user changed stands until the add-on ends.
pub(super) fn unheard(what: String, error: &Error) {
    if what == "Save" && error.kind() != Some(FaultKind::Declined) {
        log(Level::Error, error.detail());
        app::tell_warning(error.text());
    } else {
        failed(what, error);
    }
}

/// The add-on's one instance of `T`, if it was made.
pub(crate) fn injected<T: 'static>() -> Option<Rc<T>> {
    let own = with(|own| own.instances.borrow().get(&TypeId::of::<T>()).cloned())?;
    own.downcast().ok()
}

pub(crate) fn keep_instance<T: 'static>(instance: Rc<T>) {
    with(|own| own.instances.borrow_mut().insert(TypeId::of::<T>(), instance));
}

pub(crate) fn open_sheet(id: String, sheet: Rc<OpenSheet>) {
    with(|own| own.sheets.borrow_mut().insert(id, sheet));
}

pub(crate) fn close_sheet(id: &str) {
    let sheet = with(|own| own.sheets.borrow_mut().remove(id));
    drop(sheet);
}
