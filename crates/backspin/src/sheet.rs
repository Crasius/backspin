//! What the add-on opens over the app: a [`Component`] that lives as long as it is open.
//!
//! | You want | Write |
//! |---|---|
//! | a dialog | [`open`] |
//! | a few lines at what the user just clicked | [`popup`] |
//! | all of the window, as the clip viewer has it | [`stage`], with [`surface`](crate::view::surface) for its cards |

use std::rc::Rc;

use backspin_contract::Blob;
use backspin_contract::op::{Op, SheetKind};
use backspin_contract::place::Content;
pub use backspin_contract::view::SheetWidth as Width;
use backspin_contract::view::{Kind, Node, SheetParts};

use crate::action::Handler;
use crate::component::Component;
use crate::run::{self, Draw, Owners};
use crate::view::{Entry, View, entries};

/// Something that opens over the app. What it shows and what it does while it is open is its
/// [`Component`]'s; one with `#[component]` can stand on a page as well.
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
///
/// What stands around the view is said here, each only where there is something to say. A
/// [`popup`] has none of it.
///
/// ```ignore
/// impl Sheet for Rounds {
///     fn foot(&self) -> View {
///         row((
///             small(self.length()),
///             spacer(),
///             button("Cancel").on_click(sheet::close),
///             button("Make a video").primary().on_click(Self::make),
///         ))
///     }
///     fn width(&self) -> Width {
///         Width::Wide
///     }
/// }
/// ```
pub trait Sheet: Component {
    /// A line over the title: `small("12 of 24")`.
    fn head(&self) -> View {
        View::default()
    }

    /// The buttons at the bottom right. They stay where they are while the view scrolls. Without
    /// them a dialog has the app's `Close`.
    fn foot(&self) -> View {
        View::default()
    }

    /// The button that leads to the one before: `button("Round 11").on_click(Self::go_back)`. A
    /// [`stage`] shows it as the arrow at its left, which says the button's words under the pointer and
    /// is pressed with the left arrow key too. One that is [`disabled`](View::disabled) stays there
    /// and says why.
    fn previous(&self) -> View {
        View::default()
    }

    /// The same for the one after, at the right.
    fn next(&self) -> View {
        View::default()
    }

    /// What keys do while it is open and the user does not type:
    /// `vec![entry("New note", Self::write_note).key("N")]`. A [`stage`] names them below its cards.
    fn keys(&self) -> Vec<Entry> {
        Vec::new()
    }

    /// How wide a dialog is.
    fn width(&self) -> Width {
        Width::default()
    }

    /// What the user would lose if it closed now, as one sentence: `"Your note on round 12 is not
    /// saved."` The app asks with it before it closes the sheet or goes on to another one, whatever
    /// the user does for that. [`close`] never asks.
    fn unsaved(&self) -> Option<String> {
        None
    }
}

/// How the names of sheets begin; no contribution is called so.
const SHEET: &str = "sheet:";

/// A sheet that is open.
pub(crate) struct OpenSheet {
    pub(crate) draw: Draw,
    pub(crate) owners: Owners,
}

/// Opens a dialog.
pub fn open<S: Sheet>(title: impl Into<String>, sheet: S) {
    show(title.into(), sheet, SheetKind::Dialog);
}

/// Opens a small one at what the user just clicked: a list to pick from, one setting. A click
/// beside it closes it.
pub fn popup<S: Sheet>(title: impl Into<String>, sheet: S) {
    show(title.into(), sheet, SheetKind::Popup);
}

/// Opens it over all of the app, as the clip viewer opens: its cards are the
/// [`surface`](crate::view::surface)s of the view, and a view without one stands on one. The dark ground,
/// the X, Esc, the arrows and the line of keys are the app's.
///
/// ```ignore
/// sheet::stage("Round 12", Review::new(round));
///
/// impl Component for Review {
///     fn view(&self) -> View {
///         row((
///             surface((picture(&self.round.scene), self.timeline())).grow(),
///             surface(self.notes()).width(348.0),
///         ))
///     }
/// }
///
/// impl Sheet for Review {
///     fn head(&self) -> View {
///         small("12 of 24")
///     }
///     fn next(&self) -> View {
///         button("Round 13").on_click(Self::go_on)
///     }
///     fn keys(&self) -> Vec<Entry> {
///         vec![entry("New note", Self::write_note).key("N")]
///     }
/// }
/// ```
///
/// There is one stage at a time: another one takes its place. What [`app::open`](crate::app::open) opens
/// stands under it, so close it first. When the add-on stops while it is open, the app says so there.
pub fn stage<S: Sheet>(title: impl Into<String>, sheet: S) {
    show(title.into(), sheet, SheetKind::Stage);
}

fn show<S: Sheet>(title: String, mut sheet: S, kind: SheetKind) {
    if run::only_reads("opened a sheet") {
        return;
    }
    run::begin_anew(&mut sheet);
    let sheet = Rc::new(sheet);
    let id = format!("{SHEET}{}", run::next());
    let drawn = Rc::clone(&sheet);
    let owners = put_up(&id, &sheet, move |handlers| whole(&*drawn, kind, handlers));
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
        run::work_only(Op::Sheet { id: id.clone(), title, subject: Blob::default(), kind });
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

/// Has the app find what `draw` makes of `component` under the name `id`.
pub(crate) fn put_up<C: Component>(
    id: &str,
    component: &Rc<C>,
    draw: impl Fn(&mut Vec<Handler>) -> Node + 'static,
) -> Owners {
    let owners = Owners::of(Rc::clone(component) as _);
    let draw: Draw = Rc::new(move |_, handlers| Content::View(draw(handlers)));
    run::open_sheet(id.to_owned(), Rc::new(OpenSheet { draw, owners: owners.clone() }));
    owners
}

/// The view of a sheet with what stands around it. It is told as a whole also while nothing does, so
/// the view keeps its place in it, and with that what the user is typing, when something comes.
fn whole<S: Sheet>(sheet: &S, kind: SheetKind, handlers: &mut Vec<Handler>) -> Node {
    let mut view = sheet.view().into_node(handlers);
    if kind == SheetKind::Popup {
        return view;
    }
    if kind == SheetKind::Stage && !has_surface(&view) {
        view = Node { children: vec![view], ..Node::from(Kind::Surface) };
    }
    let around = [sheet.head(), sheet.foot(), sheet.previous(), sheet.next()];
    let parts = SheetParts {
        keys: entries(sheet.keys(), handlers),
        width: sheet.width(),
        unsaved: sheet.unsaved().unwrap_or_default(),
    };
    let mut children: Vec<Node> = around.map(|view| view.into_node(handlers)).into();
    children.insert(1, view);
    Node { children, ..Node::from(Kind::Sheet(Box::new(parts))) }
}

fn has_surface(node: &Node) -> bool {
    matches!(node.kind, Kind::Surface) || node.children.iter().any(has_surface)
}

/// Closes the sheet this is called in: from a handler of its view, from its `run`, or from work that one of
/// them [`spawn`](crate::spawn)ed. Another one that is open below it, or was opened from it, stays. Anywhere
/// else it closes nothing.
pub fn close() {
    let id = run::at_work();
    if id.starts_with(SHEET) {
        run::order(Op::CloseSheet { id });
    } else {
        crate::warn("`sheet::close()` was called outside of a sheet");
    }
}
