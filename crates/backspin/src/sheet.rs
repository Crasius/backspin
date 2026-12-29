//! A dialog of the add-on's own: a struct with a view, which lives as long as it is open.

use std::any::Any;
use std::rc::Rc;

use backspin_contract::Blob;
use backspin_contract::op::Op;
use backspin_contract::place::Content;

use crate::error::Result;
use crate::run::{self, Draw};
use crate::view::View;

/// A dialog over the app.
///
/// ```ignore
/// struct Phone { clip: Clip, address: State<Option<String>> }
///
/// impl Sheet for Phone {
///     fn view(&self) -> View { .. }
///     async fn run(&self) -> Result {
///         let offer = files::offer(self.clip.video(), &self.clip.title).await?;
///         self.address.set(Some(offer.url().to_owned()));
///         offer.fetched().await                  // the user closes: this ends, the offer too
///     }
/// }
///
/// sheet::open("Send to your phone", Phone { clip, address: State::default() });
/// ```
#[expect(async_fn_in_trait, reason = "an add-on is one thread: nothing here is ever sent")]
pub trait Sheet: 'static {
    fn view(&self) -> View;

    /// Runs while the sheet is open. Closing ends it where it waits, and everything it holds
    /// ends with it. An error closes the sheet, and the user reads its line.
    async fn run(&self) -> Result {
        Ok(())
    }
}

/// How the names of sheets begin; no contribution is called so.
const SHEET: &str = "sheet:";

/// A sheet that is open.
pub(crate) struct OpenSheet {
    pub(crate) draw: Draw,
    pub(crate) owner: Rc<dyn Any>,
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

fn show<S: Sheet>(title: String, sheet: S, is_popup: bool) {
    if run::only_reads("opened a sheet") {
        return;
    }
    let sheet = Rc::new(sheet);
    let id = format!("{SHEET}{}", run::next());
    let drawn = Rc::clone(&sheet);
    let open = OpenSheet {
        draw: Rc::new(move |_, handlers| Content::View(drawn.view().into_node(handlers))),
        owner: Rc::clone(&sheet) as Rc<dyn Any>,
    };
    run::open_sheet(id.clone(), Rc::new(open));

    let own = id.clone();
    let work = async move {
        let result = sheet.run().await;
        if result.is_err() {
            run::order(Op::CloseSheet { id: own });
        }
        result
    };
    let running = run::spawn(id.clone(), Some(Box::pin(work)));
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
