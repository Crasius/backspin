//! The multi-selection's page parts (`crate::logic::selection`): the keys that act on the whole
//! grid, and the selection bar that stands in the head while any clip is selected.
//!
//! - **Keys**, outside a text field and while no dialog or rename is open: Ctrl+A selects every
//!   clip shown, Escape clears the selection. While a tile's menu is open Escape closes that
//!   menu and the selection stays: the menu of a selected clip acts on the selection.
//! - **The bar** takes the head's row: the count ("3 clips selected") at the left where the title
//!   stood, and at the right Add to collection (C), the favourite star, Delete and Clear selection
//!   (the star is the one toggle every favourite shows, lit while every clip selected is a
//!   favourite; a click on a lit star takes them all out, else gives it to all; Delete is the
//!   danger button without an icon). Each action's name for a screen reader says how many clips it
//!   acts on ("Delete the 3 clips selected"). The menu of a selected clip acts on the selection
//!   too, and its keys with it (`super::menu`).

pub(super) mod tagging;

use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Align, Id, Key, Layout, Modifiers, Rect, Ui};
use ui_theme::keys;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::elide;

use super::Page;
use super::dialog::Confirming;
use crate::logic::Change;

/// The keys that act on the whole grid (module doc).
pub(super) fn keys(ui: &Ui, page: &mut Page<'_>, order: &[ClipId]) {
    // A collections popover or question takes Escape and the keys first.
    let is_busy = page.state.confirming.is_some()
        || page.state.collections.is_asking()
        || page.state.tagging.is_some();
    // A disabled page lies under the Viewer: its keys are the Viewer's.
    if is_busy || !ui.is_enabled() || keys::is_typing(ui.ctx()) {
        return;
    }
    let has_selection = !page.state.selection.is_empty() && !page.state.grid.has_menu;
    let (all, escape) = ui.input_mut(|input| {
        let all = !order.is_empty() && input.consume_key(Modifiers::COMMAND, Key::A);
        (all, has_selection && input.consume_key(Modifiers::NONE, Key::Escape))
    });
    if all {
        page.state.selection.all(order);
    }
    if escape {
        page.state.selection.clear();
    }
}

/// Gives `clips` the star, or takes it from them, as `is_favourite` says: the selection bar's star,
/// F and a menu's Favourite (all starred unstars them all, else every clip gets the star). A clip
/// that already is as asked is left alone.
pub(super) fn favourite(page: &mut Page<'_>, clips: &[ClipId], is_favourite: bool) {
    for &clip in clips {
        let is_now = page.model.entry(clip).is_some_and(|entry| entry.sidecar.favourite);
        if is_now != is_favourite {
            page.changes.push((clip, Change::Favourite(is_favourite)));
        }
    }
}

/// "1 clip" or "3 clips".
fn clips(count: usize) -> String {
    if count == 1 { "1 clip".to_owned() } else { format!("{count} clips") }
}

/// The selection bar in the head's `row` (module doc).
pub(super) fn bar(ui: &mut Ui, row: Rect, page: &mut Page<'_>) {
    let count = page.state.selection.len();
    let palette = theme::palette(ui.ctx());
    let what = clips(count);
    let order = page.order();
    let chosen: Vec<ClipId> = page.state.selection.in_order(&order).collect();
    let is_all_starred = !chosen.is_empty()
        && chosen
            .iter()
            .all(|&clip| page.model.entry(clip).is_some_and(|entry| entry.sidecar.favourite));
    let star_name = if is_all_starred {
        format!("Remove the {what} selected from favourites")
    } else {
        format!("Add the {what} selected to favourites")
    };
    let collect_name = format!("Add the {what} selected to a collection");
    let delete_name = format!("Delete the {what} selected");
    let asked = ui_widgets::within(ui, row, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
            let clear = Button::icon(icons::X, "Clear selection (Esc)").head();
            let clear = clear.named("Clear selection").show(ui);
            let delete = Button::danger("Delete").head().named(&delete_name).show(ui);
            let star = buttons::favourite(is_all_starred).head().named(&star_name).show(ui);
            let collect = Button::secondary("Add to collection").with_icon(icons::STACK);
            let collect = collect.tooltip("Add to a collection (C)").head().named(&collect_name);
            let collect = collect.show(ui);
            let left = ui.min_rect().left();
            let collect = collect.clicked().then_some((collect.rect, collect.id));
            ((star.clicked(), delete.clicked(), clear.clicked()), collect, left)
        })
        .inner
    });
    let ((star, delete, clear), collect, left) = asked;
    let room = Rect::from_min_max(
        row.min,
        egui::pos2((left - row.height() / 2.0).max(row.left()), row.bottom()),
    );
    let text = format!("{what} selected");
    let shown = (text.as_str(), TypeRole::Heading.font(), palette.text_primary);
    let response =
        elide::in_rect(ui, room, Id::unique("library selection count"), shown, Align::Min);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(text.as_str());
    });
    if star {
        favourite(page, &chosen, !is_all_starred);
    }
    if let Some((anchor, from)) = collect {
        super::collections::open_quick_with(page, chosen.clone(), anchor, Some(from));
    }
    if delete && !chosen.is_empty() {
        page.state.confirming = Some(Confirming::new(chosen));
    }
    if clear {
        page.state.selection.clear();
    }
}
