//! The delete confirmation: the app's dialog (`ui_widgets::layout::dialog`) that names the clip, or
//! the count and the size of the selection, and says plainly that they are deleted permanently: no
//! Recycle Bin holds them. "Delete clip" ("Delete 3 clips") has the focus, so Delete then Enter
//! deletes from the keyboard; Escape, a click on the veil and Cancel keep the clips. A confirmed
//! delete of several clears the selection, and every clip goes on its own: one that stays leaves
//! its own notice, the others still go.
//!
//! **A clip with a copy elsewhere**: the dialog of one clip asks its add-on whether the copy may go
//! too. While the add-on allows it, a check box "Also delete the copy on Backblaze B2" stands under
//! the sentence, on by default for a clip only there; while it does not, its reason does. With the
//! box on the copy goes first, for good, and the clip here only once the add-on says it is gone
//! ([`crate::AddonAsk::then_delete`]); a copy that stays never takes the clip here with it.
//!
//! **An add-on's question**: an entry of an add-on that asks first ([`Asking`]) shows its title,
//! its sentence and its answers, a destructive one in the error colour, the one it suggests as the
//! main button, and Cancel. A question whose answers say what they come to ([`Answer::detail`]) is a
//! list: its answers stand one below the other as rows, the detail at the right end, and the
//! suggested one has the focus as it opens, so Enter takes it and Up and Down walk the others.

use bsp_model::clip::ClipPlace;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::library::ClipEntry;
use egui::{Id, Ui, vec2};
use ui_theme::theme::{self, tokens};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::toggles::checkbox;
use ui_widgets::layout::dialog;

use super::card::{Answer, Confirm, DELETE_REMOTE, Offer};
use super::collections::rows::{self, Look, ROW};
use super::{Action, AddonAsk, Page, View};
use crate::logic::{Change, place, words};

/// The clips a delete waits on the user's answer for: one from a card, or the selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Confirming {
    pub ids: Vec<ClipId>,
    is_new: bool,
    /// The user's "also there", once the dialog showed the box.
    also_there: Option<bool>,
}

impl Confirming {
    pub fn new(ids: Vec<ClipId>) -> Self {
        Self { ids, is_new: true, also_there: None }
    }
}

/// An add-on's entry waiting on the user's answer (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asking {
    clip: ClipId,
    offer: Offer,
    confirm: Confirm,
    is_new: bool,
}

impl Asking {
    pub fn new(clip: ClipId, offer: Offer, confirm: Confirm) -> Self {
        Self { clip, offer, confirm, is_new: true }
    }
}

/// The sentence of one clip's delete (module doc).
const GONE_FOR_GOOD: &str = "The clip is deleted permanently. This can't be undone.";

/// What the dialog says: its question, its sentence and its button.
struct Said {
    heading: String,
    body: String,
    button: String,
}

/// One clip by its title; several by their count and their size together.
fn said(entries: &[&ClipEntry]) -> Option<Said> {
    match entries {
        [] => None,
        [entry] => Some(Said {
            heading: format!("Delete \u{201c}{}\u{201d}?", words::title(&entry.sidecar)),
            body: GONE_FOR_GOOD.to_owned(),
            button: "Delete clip".to_owned(),
        }),
        several => {
            let count = several.len();
            let size =
                several.iter().fold(ByteSize::ZERO, |sum, entry| sum.saturating_add(entry.size));
            Some(Said {
                heading: format!("Delete {count} clips?"),
                body: format!(
                    "The {count} clips, {size} together, are deleted permanently. This can't be \
                     undone."
                ),
                button: format!("Delete {count} clips"),
            })
        }
    }
}

pub(super) fn show(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    ask(ui, page, view);
    let Some(mut confirming) = page.state.confirming.take() else {
        return;
    };
    let entries: Vec<&ClipEntry> =
        confirming.ids.iter().filter_map(|&id| page.model.entry(id)).collect();
    let Some(mut said) = said(&entries) else {
        return;
    };
    let copy = there(page, view, &entries);
    if let Some(copy) = &copy {
        said.body.clone_from(&copy.body);
    }
    let modal = dialog::show(ui.ctx(), Id::unique("library delete"), dialog::WIDTH, |ui| {
        dialog::title(ui, &said.heading);
        dialog::text(ui, &said.body);
        if let Some(copy) = &copy {
            also_there(ui, copy, &mut confirming);
        }
        dialog::foot(ui, |ui| {
            let delete = Button::danger(&said.button).show(ui);
            let cancel = Button::secondary("Cancel").show(ui);
            if confirming.is_new {
                delete.request_focus();
            }
            (delete.clicked(), cancel.clicked())
        })
    });
    let (is_deleted, is_cancelled) = modal.inner;
    let remote = copy.as_ref().and_then(|copy| copy.offer.clone());
    if let (true, Some(offer), Some(true), [entry]) =
        (is_deleted, remote, confirming.also_there, entries.as_slice())
    {
        let ask = AddonAsk { then_delete: true, ..AddonAsk::of(entry.id, &offer, None) };
        view.actions.push(Action::Addon(ask));
    } else if is_deleted {
        let ids: Vec<ClipId> = entries.iter().map(|entry| entry.id).collect();
        page.changes.extend(ids.iter().map(|&id| (id, Change::Delete)));
        if ids.len() > 1 {
            page.state.selection.clear();
            page.batch = ids;
        }
    } else if !is_cancelled && !modal.should_close() {
        page.state.confirming = Some(Confirming { is_new: false, ..confirming });
    }
}

/// The copy of the one clip a delete asks about (module doc, A clip with a copy elsewhere).
struct Copy {
    /// The add-on's delete of the copy, while it allows it.
    offer: Option<Offer>,
    /// Why the copy cannot go, while the add-on says so.
    refused: Option<String>,
    place: String,
    is_only_there: bool,
    body: String,
}

/// What the dialog of `entries` says about a copy: `None` for several clips or a clip without
/// a copy.
fn there(page: &Page<'_>, view: &View<'_>, entries: &[&ClipEntry]) -> Option<Copy> {
    let [entry] = entries else { return None };
    let (label, is_only_there) = match page.model.place(entry)? {
        ClipPlace::ThisPc => return None,
        ClipPlace::ThisPcAnd { label } => (place::short(&label).to_owned(), false),
        ClipPlace::Only { label } => (place::short(&label).to_owned(), true),
    };
    let offers = view.copies.map(|copies| copies.offers(entry.id)).unwrap_or_default();
    let delete = offers.into_iter().find(|offer| offer.action == DELETE_REMOTE);
    let refused = delete.as_ref().and_then(|offer| offer.disabled.clone());
    let offer = delete.filter(|offer| offer.disabled.is_none());
    let body = if is_only_there {
        format!("Its sidecar and picture are deleted permanently. Its video is only on {label}.")
    } else {
        GONE_FOR_GOOD.to_owned()
    };
    Some(Copy { offer, refused, place: label, is_only_there, body })
}

/// The "also there" box, or why the copy stays.
fn also_there(ui: &mut Ui, copy: &Copy, confirming: &mut Confirming) {
    let palette = theme::palette(ui.ctx());
    if copy.offer.is_some() {
        let mut on = *confirming.also_there.get_or_insert(copy.is_only_there);
        let label = format!("Also delete the copy on {}", copy.place);
        ui.add_space(tokens::SPACE_S);
        if checkbox(ui, &mut on, &label).changed() {
            confirming.also_there = Some(on);
        }
        if on {
            let gone = format!("The copy on {} is deleted permanently too.", copy.place);
            dialog::text_in(ui, &gone, palette.warning);
        }
    } else {
        let why = copy.refused.as_deref().unwrap_or("Its add-on has not answered yet.");
        dialog::text(ui, &format!("The copy on {} stays. {why}", copy.place));
    }
}

/// An add-on's question (module doc), while one waits.
fn ask(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let Some(mut asking) = page.state.asking.take() else {
        return;
    };
    let id = Id::unique("library add-on question");
    let modal = dialog::show(ui.ctx(), id, dialog::WIDTH, |ui| {
        dialog::title(ui, &asking.confirm.title);
        dialog::text(ui, &asking.confirm.text);
        let answers = &asking.confirm.answers;
        if answers.iter().any(|answer| answer.detail.is_some()) {
            let picked = list(ui, answers, asking.is_new);
            let cancel = dialog::foot(ui, |ui| Button::secondary("Cancel").show(ui).clicked());
            return (picked, cancel);
        }
        dialog::foot(ui, |ui| {
            let mut picked = None;
            for answer in answers.iter().rev() {
                let button = if answer.destructive {
                    Button::danger(&answer.label)
                } else if answer.suggested {
                    Button::primary(&answer.label)
                } else {
                    Button::secondary(&answer.label)
                };
                if button.show(ui).clicked() {
                    picked = Some(answer.id.clone());
                }
            }
            (picked, Button::secondary("Cancel").show(ui).clicked())
        })
    });
    let should_close = modal.should_close();
    let (picked, is_cancelled) = modal.inner;
    if let Some(choice) = picked {
        let ask = AddonAsk::of(asking.clip, &asking.offer, Some(choice));
        view.actions.push(Action::Addon(ask));
    } else if !is_cancelled && !should_close {
        asking.is_new = false;
        page.state.asking = Some(asking);
    }
}

/// The answers of a question that is a list (module doc); the id of the one picked.
fn list(ui: &mut Ui, answers: &[Answer], is_new: bool) -> Option<String> {
    dialog::gap(ui);
    let mut ids = Vec::new();
    let mut picked = None;
    for answer in answers {
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW));
        let id = ui.scope_id().with(&answer.id);
        let tail = answer.detail.as_deref().unwrap_or_default();
        let look = Look { tail, is_danger: answer.destructive, ..Look::plain(&answer.label) };
        let row = rows::row(ui, (id, rect), &look);
        if is_new && answer.suggested {
            row.request_focus();
        }
        if row.clicked() {
            picked = Some(answer.id.clone());
        }
        ids.push(id);
    }
    if let Some(next) = rows::arrows(ui.ctx(), &ids).and_then(|at| ids.get(at)) {
        ui.memory_mut(|memory| memory.request_focus(*next));
    }
    picked
}
