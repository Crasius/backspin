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

use super::components::Gone;
use super::{components, drawing, failed, log, name_here, redraw, views, warn_once, with};
use crate::action::{Handler, both};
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

/// The rows the app wants of a list, and whether the view still had the list when it was drawn last.
pub(super) struct Rows {
    wanted: (u32, u32),
    is_asked: bool,
}

/// The view begins to be drawn: what it names from here on is its own.
pub(super) fn begin_names(view: ViewId) {
    with(|own| {
        own.lives.take();
        own.names.borrow_mut().begin();
        if let Some(live) = own.views.borrow_mut().get_mut(&view) {
            live.locals.values_mut().for_each(|own| own.is_asked = false);
            live.rows.values_mut().for_each(|own| own.is_asked = false);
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
        live.rows.retain(|_, own| own.is_asked);
        let locals = live.locals.extract_if(.., |_, own| !own.is_asked).collect::<Vec<_>>();
        Some((locals, components::not_asked(&mut live.instances)))
    });
    if let Some((locals, instances)) = gone {
        let locals = locals.into_iter().map(|own| Gone::Kept(Box::new(own)));
        components::goes(instances.into_iter().chain(locals));
    }
    let Content::View(node) = content else { return };
    let lives = lives.into_iter().map(|own| {
        let mut own = own.borrow_mut();
        let told = [own.handler.take(), own.on_reach.take()];
        own.live.action = told.into_iter().flatten().reduce(both).map(|handler| {
            handlers.push(handler);
            u32::try_from(handlers.len() - 1).unwrap_or(u32::MAX)
        });
        own.live.clone()
    });
    node.look.lives = lives.collect();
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

/// The first row and the count of those a list is asked for, until the app says which it wants.
const FIRST_ROWS: (u32, u32) = (0, 40);

/// Which [`list`](crate::view::list) a view is. The view that made it hears which rows the app wants of
/// it, and makes them.
#[derive(Clone)]
pub(crate) struct List {
    view: Option<ViewId>,
    name: String,
}

impl List {
    /// The one that is called `key` where the view stands now.
    pub(crate) fn here(key: &str) -> Self {
        Self { view: drawing(), name: name_here(key) }
    }

    /// The first row and the count of those the app wants.
    pub(crate) fn rows(&self) -> (u32, u32) {
        with(|own| Some(own.views.borrow().get(&self.view?)?.rows.get(&self.name)?.wanted))
            .unwrap_or(FIRST_ROWS)
    }

    /// Takes the rows the app wants.
    pub(crate) fn handler(&self) -> Handler {
        let Self { view, name } = self.clone();
        Handler::new(move |value| {
            if let (Some(view), Value::Range { first, count }) = (view, value) {
                with(|own| {
                    if let Some(live) = own.views.borrow_mut().get_mut(&view) {
                        let rows = Rows { wanted: (first, count), is_asked: true };
                        live.rows.insert(name.clone(), rows);
                    }
                });
                redraw([view]);
            }
            None
        })
    }

    /// It goes to the app. What the app wants of it is kept for as long as it does.
    pub(crate) fn is_sent(&self) {
        if self.view != drawing() {
            let (_, count) = FIRST_ROWS;
            return warn_once(
                "list(..)",
                &format!(
                    "was made in a `Memo`, in a handler or in another view than the one that shows it, \
                     so the app cannot ask for more than its first {count} rows: hand over a component \
                     that makes the list in its `view`"
                ),
            );
        }
        with(|own| {
            let mut views = own.views.borrow_mut();
            let live = self.view.and_then(|view| views.get_mut(&view));
            if let Some(rows) = live.and_then(|live| live.rows.get_mut(&self.name)) {
                rows.is_asked = true;
            }
        });
    }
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

/// A sheet is closed. All that stood in it ends now, however long the app still shows it.
pub(crate) fn close_sheet(id: &str) {
    let sheet = with(|own| own.sheets.borrow_mut().remove(id));
    views::close_all(id);
    if let Some(sheet) = sheet {
        sheet.owners.end();
        components::retire_memos(sheet.owners.this());
    }
}
