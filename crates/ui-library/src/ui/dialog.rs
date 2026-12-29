//! The delete confirmation: the app's dialog (`ui_widgets::layout::dialog`) that names the clip, or
//! the count and the size of the selection, and says plainly that they are deleted permanently: no
//! Recycle Bin holds them. "Delete clip" ("Delete 3 clips") has the focus, so Delete then Enter
//! deletes from the keyboard; Escape, a click on the veil and Cancel keep the clips. A confirmed
//! delete of several clears the selection, and every clip goes on its own: one that stays leaves
//! its own notice, the others still go.
//!
//! **Clips with a copy elsewhere** ([`copies`]): the dialog names every place that keeps a copy of
//! the clips, one or several, and how many. While the place's add-on allows it, a check box "Also
//! delete the 12 copies on Backblaze B2" stands there with what happens to them; while it does not,
//! its reason does. The box is off, but on when every clip is only there. The dialog asks the
//! add-ons as it opens, whichever way the user came; until one answers, its copies stay. With the
//! box on the copy goes first, for good, and the clip here only once the add-on says it is gone
//! ([`crate::AddonAsk::then_delete`]); a copy that stays never takes the clip here with it.
//!
//! **An add-on's question**: an entry of an add-on that asks first ([`Asking`]) shows its title,
//! its sentence and its answers, a destructive one in the error colour, and Cancel.

mod copies;

use std::collections::HashSet;

use bsp_i18n::t;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::library::ClipEntry;
use egui::{Id, Ui};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};

use self::copies::{Place, Ticks};
use super::card::{Confirm, Offer};
use super::{Action, AddonAsk, Page, View};
use crate::logic::{Change, words};

/// The clips a delete waits on the user's answer for: one from a card, or the selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Confirming {
    pub ids: Vec<ClipId>,
    is_new: bool,
    ticks: Ticks,
}

impl Confirming {
    pub fn new(ids: Vec<ClipId>) -> Self {
        Self { ids, is_new: true, ticks: Ticks::new() }
    }
}

/// "Remove input data" of a clip waits on the user's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Removing {
    clip: ClipId,
    is_new: bool,
}

impl Removing {
    pub const fn new(clip: ClipId) -> Self {
        Self { clip, is_new: true }
    }
}

/// An add-on's entry waiting on the user's answer (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asking {
    clip: ClipId,
    offer: Offer,
    confirm: Confirm,
}

impl Asking {
    pub fn new(clip: ClipId, offer: Offer, confirm: Confirm) -> Self {
        Self { clip, offer, confirm }
    }
}

/// What the dialog says: its question, its sentence and its button.
struct Said {
    heading: String,
    body: String,
    button: String,
}

/// One clip by its title; several by their count and, of those here, their size together. What
/// goes is said of this PC as soon as a copy is elsewhere.
fn said(page: &Page<'_>, entries: &[&ClipEntry], places: &[Place]) -> Option<Said> {
    match entries {
        [] => None,
        [entry] => Some(Said {
            heading: t!("delete.one.title", title = words::title(&entry.sidecar)),
            body: match places.iter().find(|place| place.is_all()) {
                Some(there) => t!("delete.copy.only_there", place = there.name()),
                None => t!("delete.one.body").to_owned(),
            },
            button: t!("delete.one.yes").to_owned(),
        }),
        several => {
            let count = several.len();
            let here = || several.iter().filter(|entry| page.model.is_here(entry.id));
            let size = here().fold(ByteSize::ZERO, |sum, entry| sum.saturating_add(entry.size));
            let size = size.to_string();
            let body = match here().count() {
                0 => t!("delete.many.only_there").to_owned(),
                _ if places.is_empty() => t!("delete.many.body", count, size),
                here => t!("delete.many.here", count = here, size),
            };
            Some(Said {
                heading: t!("delete.many.title", count),
                body,
                button: t!("delete.many.yes", count),
            })
        }
    }
}

pub(super) fn show(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    ask(ui, page, view);
    remove_input(ui, page);
    let Some(mut confirming) = page.state.confirming.take() else {
        return;
    };
    let entries: Vec<&ClipEntry> =
        confirming.ids.iter().filter_map(|&id| page.model.entry(id)).collect();
    let places = copies::places(page, view, &entries);
    let Some(said) = said(page, &entries, &places) else {
        return;
    };
    if confirming.is_new && view.copies.is_some() && !places.is_empty() {
        view.actions.push(Action::AskOffers(confirming.ids.clone()));
    }
    let modal = dialog::show(ui.ctx(), Id::unique("library delete"), dialog::WIDTH, |ui| {
        dialog::title(ui, &said.heading);
        dialog::text(ui, &said.body);
        for place in &places {
            place.show(ui, &mut confirming.ticks);
        }
        dialog::foot(ui, |ui| {
            let delete = Button::danger(&said.button).show(ui);
            let cancel = Button::secondary(t!("delete.cancel")).show(ui);
            if confirming.is_new {
                delete.request_focus();
            }
            (delete.clicked(), cancel.clicked())
        })
    });
    let (is_deleted, is_cancelled) = modal.inner;
    if is_deleted {
        let ids: Vec<ClipId> = entries.iter().map(|entry| entry.id).collect();
        let asks: Vec<AddonAsk> =
            places.iter().flat_map(|place| place.asks(&confirming.ticks)).collect();
        let first: HashSet<ClipId> = asks.iter().map(|ask| ask.clip).collect();
        view.actions.extend(asks.into_iter().map(Action::Addon));
        let now = ids.iter().filter(|id| !first.contains(*id));
        page.changes.extend(now.map(|&id| (id, Change::Delete)));
        if ids.len() > 1 {
            page.state.selection.clear();
            page.batch = ids;
        }
    } else if !is_cancelled && !modal.should_close() {
        page.state.confirming = Some(Confirming { is_new: false, ..confirming });
    }
}

/// The question before the input recorded with a clip goes for good.
fn remove_input(ui: &Ui, page: &mut Page<'_>) {
    let Some(Removing { clip, is_new }) = page.state.removing.take() else { return };
    let Some(entry) = page.model.entry(clip) else { return };
    let title = t!("remove_input.title", title = words::title(&entry.sidecar));
    let question = Question {
        id: Id::unique("library remove input"),
        title: &title,
        lines: &[t!("remove_input.body")],
        yes: t!("remove_input.yes"),
        is_destructive: true,
        focus: Focus::Yes,
        is_new,
    };
    match dialog::ask(ui.ctx(), &question) {
        Answer::Yes => page.changes.push((clip, Change::RemoveInput)),
        Answer::No => {}
        Answer::Open => page.state.removing = Some(Removing { clip, is_new: false }),
    }
}

/// An add-on's question (module doc), while one waits.
fn ask(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let Some(asking) = page.state.asking.take() else {
        return;
    };
    let id = Id::unique("library add-on question");
    let modal = dialog::show(ui.ctx(), id, dialog::WIDTH, |ui| {
        dialog::title(ui, &asking.confirm.title);
        dialog::text(ui, &asking.confirm.text);
        dialog::foot(ui, |ui| {
            let mut picked = None;
            for answer in asking.confirm.answers.iter().rev() {
                let button = if answer.destructive {
                    Button::danger(&answer.label)
                } else {
                    Button::secondary(&answer.label)
                };
                if button.show(ui).clicked() {
                    picked = Some(answer.id.clone());
                }
            }
            (picked, Button::secondary(t!("delete.cancel")).show(ui).clicked())
        })
    });
    let should_close = modal.should_close();
    let (picked, is_cancelled) = modal.inner;
    if let Some(choice) = picked {
        let ask = AddonAsk::of(asking.clip, &asking.offer, Some(choice));
        view.actions.push(Action::Addon(ask));
    } else if !is_cancelled && !should_close {
        page.state.asking = Some(asking);
    }
}
