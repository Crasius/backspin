//! What the runtime holds for a view and for the add-on between two turns: the rows a list is asked
//! for, what the components of a view remember, the open sheets and the instances made once.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;

use backspin_contract::message::{Level, ViewId};
use backspin_contract::op::FaultKind;
use backspin_contract::place::Content;
use backspin_contract::view::Value;

use super::{components, drawing, failed, log, redraw, warn_once, with};
use crate::action::Handler;
use crate::error::Error;
use crate::services::app;
use crate::sheet::OpenSheet;
use crate::state::State;
use crate::view::Draft;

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

/// What a component remembers, and whether the view still asked for it when it was drawn last.
pub(super) struct Local {
    value: Box<dyn Any>,
    is_asked: bool,
    /// The line that asked for it last.
    line: &'static Location<'static>,
}

/// The view begins to be drawn: what it names from here on is its own.
pub(super) fn begin_names(view: ViewId) {
    with(|own| {
        own.lives.take();
        own.scope.take();
        if let Some(live) = own.views.borrow_mut().get_mut(&view) {
            live.locals.values_mut().for_each(|own| own.is_asked = false);
            components::begin_components(&mut live.instances);
        }
    });
}

/// The view is drawn: what it named goes with it to the app, and what no component of it asked for
/// any more is forgotten.
pub(super) fn end_names(view: ViewId, content: &mut Content, handlers: &mut Vec<Handler>) {
    let lives = with(|own| own.lives.take());
    let gone = with(|own| {
        let mut views = own.views.borrow_mut();
        let live = views.get_mut(&view)?;
        let locals = live.locals.extract_if(.., |_, own| !own.is_asked).collect::<Vec<_>>();
        Some((locals, components::not_asked(&mut live.instances)))
    });
    // What an author keeps may do something when it goes, so nothing is borrowed here.
    if let Some((locals, instances)) = gone {
        drop(locals);
        components::leave(instances);
    }
    let Content::View(node) = content else { return };
    let lives = lives.into_iter().map(|own| {
        let mut own = own.borrow_mut();
        own.live.action = own.handler.take().map(|handler| {
            handlers.push(handler);
            u32::try_from(handlers.len() - 1).unwrap_or(u32::MAX)
        });
        own.live.clone()
    });
    node.look.lives = lives.collect();
}

/// The whole name of what is called so in the scope the view stands in.
pub(crate) fn name_here(name: &str) -> String {
    with(|own| format!("{}{name}", own.scope.borrow()))
}

/// The value in the app that is called so in the scope the view stands in; `make` gets its whole
/// name.
pub(crate) fn live(name: &str, make: impl FnOnce(String) -> Draft) -> Rc<RefCell<Draft>> {
    let key = name_here(name);
    with(|own| {
        let mut lives = own.lives.borrow_mut();
        if let Some(same) = lives.iter().find(|own| own.borrow().live.key == key) {
            return Rc::clone(same);
        }
        let new = Rc::new(RefCell::new(make(key)));
        lives.push(Rc::clone(&new));
        new
    })
}

/// The value of the add-on that is called so in the scope the view stands in, as it was left; a new
/// one that is `start` at first. Outside of a view there is nothing it could belong to, so each is
/// new there.
///
/// Two lines of a view that say the same name mean the same value. One line that says it twice is a
/// function that stands there twice, and hardly means that.
pub(crate) fn local<T: 'static>(
    name: &str,
    start: T,
    line: &'static Location<'static>,
) -> State<T> {
    let Some(view) = drawing() else { return State::new(start) };
    let key = name_here(name);
    let (value, is_again) = with(|own| {
        let mut views = own.views.borrow_mut();
        let Some(shown) = views.get_mut(&view) else { return (State::new(start), false) };
        if let Some(own) = shown.locals.get_mut(&key)
            && let Some(value) = own.value.downcast_ref::<State<T>>()
        {
            let is_again = own.is_asked && own.line == line;
            (own.is_asked, own.line) = (true, line);
            return (value.clone(), is_again);
        }
        let made = State::new(start);
        let value = Box::new(made.clone());
        shown.locals.insert(key, Local { value, is_asked: true, line });
        (made, false)
    });
    if is_again {
        warn_once(
            &format!("local(\"{name}\", ..)"),
            &format!(
                "is asked for more than once in a view by the same line ({line}), so all of them \
                 have one value: use `each(..)`, `scope(..)` or a component"
            ),
        );
    }
    value
}

/// Runs `make` with names of its own ([`live`], [`local`]).
pub(crate) fn scoped<R>(id: &str, make: impl FnOnce() -> R) -> R {
    let before = with(|own| {
        let mut scope = own.scope.borrow_mut();
        let before = scope.len();
        scope.push_str(id);
        scope.push('/');
        before
    });
    let all = make();
    with(|own| own.scope.borrow_mut().truncate(before));
    all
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
    Handler::new(move |value| {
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
