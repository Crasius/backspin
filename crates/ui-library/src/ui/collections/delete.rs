//! The one question before a collection goes: "Delete “Highlights”?", the sub-collections that go
//! with it by name, and that its clips stay in the library. Cancel has the focus, so Enter keeps
//! the collection; Escape, a click on the veil and Cancel keep it too. No undo toast follows a
//! delete.
//!
//! A deleted collection's id stays in the sidecars of its clips until each is written next
//! (`crate::sources::Writes`, `bsp_model::collection::member::cleaned`): nothing shows it, and no
//! sidecar is written for it alone.

use bsp_model::collection::{Collection, CollectionId};
use egui::{Id, Ui};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;

use crate::ui::{Page, View};

/// What the question says for `id`: its heading and its two sentences.
fn said(page: &Page<'_>, id: CollectionId) -> Option<(String, String, String)> {
    let collections = page.shelf.collections();
    let held = collections.get(id)?;
    let heading = format!("Delete \u{201c}{}\u{201d}?", held.name());
    let below: Vec<&str> = collections
        .subtree(id)
        .into_iter()
        .skip(1)
        .filter_map(|sub| collections.get(sub).map(Collection::name))
        .collect();
    let subs = match below.as_slice() {
        [] => String::new(),
        [one] => format!("Its sub-collection, {one}, goes with it."),
        [rest @ .., last] => {
            format!(
                "Its {} sub-collections, {} and {last}, go with it.",
                below.len(),
                rest.join(", ")
            )
        }
    };
    let clips = match page.shelf.index.count(id) {
        0 => "No clip is in it; your library stays as it is.".to_owned(),
        1 => "The 1 clip stays in your library.".to_owned(),
        count => format!("The {count} clips stay in your library."),
    };
    Some((heading, subs, clips))
}

/// Draws the question while a delete waits on it.
pub(super) fn show(ui: &Ui, page: &mut Page<'_>, view: &mut View<'_>) {
    let Some(id) = page.state.collections.deleting else {
        return;
    };
    let Some((heading, subs, clips)) = said(page, id) else {
        page.state.collections.deleting = None;
        return;
    };
    let modal = dialog::show(ui.ctx(), Id::unique("collections delete"), dialog::WIDTH, |ui| {
        dialog::title(ui, &heading);
        for words in [&subs, &clips].into_iter().filter(|words| !words.is_empty()) {
            dialog::text(ui, words);
        }
        dialog::foot(ui, |ui| {
            let delete = Button::danger("Delete collection").show(ui);
            let cancel = Button::secondary("Cancel").tooltip("Keep it (Esc)").show(ui);
            let is_first = ui.memory(|memory| {
                memory.focused().is_none_or(|focused| focused != delete.id && focused != cancel.id)
            });
            if is_first {
                cancel.request_focus();
            }
            (delete.clicked(), cancel.clicked())
        })
    });
    let (is_deleted, is_cancelled) = modal.inner;
    if is_cancelled || modal.should_close() {
        page.state.collections.deleting = None;
        return;
    }
    if !is_deleted {
        return;
    }
    page.state.collections.deleting = None;
    let now = ui.input(|input| input.time);
    let Some(gone) = super::change(page, view, now, |collections| collections.delete(id)) else {
        return;
    };
    if page.filter.collection.is_some_and(|picked| gone.contains(&picked)) {
        page.filter.collection = None;
    }
    let state = &mut page.state.collections;
    state.without_subs.retain(|held| !gone.contains(held));
    state.folded.retain(|held| !gone.contains(held));
    state.rail.focus(super::rail::RowKey::All);
    page.derive();
}
