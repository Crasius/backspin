//! A dialog of the add-on's own: a [`Component`] over the app, which lives as long as it is open.

use std::rc::Rc;

use backspin_contract::Blob;
use backspin_contract::op::Op;
use backspin_contract::place::Content;

use crate::component::Component;
use crate::run::{self, Draw, Owners};

/// A dialog over the app. What it shows and what it does while it is open is its [`Component`]'s;
/// one with `#[component]` can stand on a page as well.
///
/// ```ignore
/// struct Phone { clip: Clip, address: State<Option<String>> }
///
/// impl Component for Phone {
///     fn view(&self) -> View { .. }
///     async fn run(&self) -> Result {
///         let offer = files::offer(self.clip.video(), &self.clip.title).await?;
///         self.address.set(Some(offer.url().to_owned()));
///         offer.fetched().await                  // the user closes: this ends, the offer too
///     }
/// }
///
/// impl Sheet for Phone {}
///
/// sheet::open("Send to your phone", Phone { clip, address: State::default() });
/// ```
///
/// Closing ends its `run` where it waits. An error there closes the sheet, and the user reads its
/// line.
///
/// One with `#[component]` begins anew each time it opens, also as a copy of one that is open. So what it
/// begins with is an input of it or stands in a `#[default(..)]`.
pub trait Sheet: Component {}

/// How the names of sheets begin; no contribution is called so.
const SHEET: &str = "sheet:";

/// A sheet that is open.
pub(crate) struct OpenSheet {
    pub(crate) draw: Draw,
    pub(crate) owners: Owners,
}

/// Opens a sheet.
pub fn open<S: Sheet>(title: impl Into<String>, sheet: S) {
    show(title.into(), sheet, false);
}

/// Opens a small one at what the user just clicked: a list to pick from, one setting. A click
/// beside it closes it.
pub fn popup<S: Sheet>(title: impl Into<String>, sheet: S) {
    show(title.into(), sheet, true);
}

fn show<S: Sheet>(title: String, mut sheet: S, is_popup: bool) {
    if run::only_reads("opened a sheet") {
        return;
    }
    run::begin_anew(&mut sheet);
    let sheet = Rc::new(sheet);
    let id = format!("{SHEET}{}", run::next());
    let owners = put_up(&id, &sheet);
    let own = id.clone();
    let work = async move {
        let result = sheet.run().await;
        if result.is_err() {
            run::order(Op::CloseSheet { id: own });
        }
        result
    };
    let running = run::owned(Some(owners), || run::spawn(id.clone(), Some(Box::pin(work))));
    let closed =
        run::work_only(Op::Sheet { id: id.clone(), title, subject: Blob::default(), is_popup });
    let wait = async move {
        let result = closed.await;
        if let Some(running) = running {
            run::cancel(running);
        }
        run::close_sheet(&id);
        result
    };
    run::spawn("sheet", Some(Box::pin(wait)));
}

/// Has the app find the view of `component` under the name `id`.
pub(crate) fn put_up<C: Component>(id: &str, component: &Rc<C>) -> Owners {
    let owners = Owners::of(Rc::clone(component) as _, None);
    let drawn = Rc::clone(component);
    let draw: Draw = Rc::new(move |_, handlers| Content::View(drawn.view().into_node(handlers)));
    run::open_sheet(id.to_owned(), Rc::new(OpenSheet { draw, owners: owners.clone() }));
    owners
}

/// Closes the sheet this is called in: from a handler of its view or from its `run`. Another one
/// that is open below it, or was opened from it, stays. Anywhere else it closes nothing.
pub fn close() {
    let id = run::at_work();
    if id.starts_with(SHEET) {
        run::order(Op::CloseSheet { id });
    } else {
        crate::warn("`sheet::close()` was called outside of a sheet");
    }
}
