//! The multi-selection's page parts (`crate::logic::selection`): the keys that act on the whole
//! grid, and the selection bar that stands in the head while any clip is selected.
//!
//! - **Keys**, outside a text field and while no dialog or rename is open: Ctrl+A selects every
//!   clip shown, Escape clears the selection. While a tile's menu is open Escape closes that
//!   menu and the selection stays: the menu of a selected clip acts on the selection.
//! - **The bar** takes the head's row: the count ("3 clips selected") at the left where the title
//!   stood, and at the right the add-ons' buttons (Add to collection), the favourite star, Delete
//!   and Clear selection
//!   (the star is the one toggle every favourite shows, lit while every clip selected is a
//!   favourite; a click on a lit star takes them all out, else gives it to all; Delete is the
//!   danger button without an icon). Each action's name for a screen reader says how many clips it
//!   acts on ("Delete the 3 clips selected"). The menu of a selected clip acts on the selection
//!   too, and its keys with it (`super::menu`).

use backspin_contract::place::{Place, counted};
use bsp_i18n::t;
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Align, Id, Key, Layout, Modifiers, Rect, Ui};
use ui_theme::keys;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::elide;

use super::Page;
use super::added::menu;
use super::dialog::Confirming;
use crate::logic::Change;

/// The keys that act on the whole grid (module doc).
pub(super) fn keys(ui: &Ui, page: &mut Page<'_>, order: &[ClipId]) {
    // A question or a popover over the page takes Escape and the keys first.
    let is_busy = page.state.confirming.is_some() || page.is_covered;
    // A disabled page lies under the Viewer: its keys are the Viewer's.
    if is_busy || !ui.is_enabled() || keys::is_typing(ui.ctx()) {
        return;
    }
    let has_selection = !page.state.selection.is_empty() && !page.state.grid.has_menu;
    let (all, escape) = ui.input_mut(|input| {
        let all = !order.is_empty() && keys::consume_exact(input, Modifiers::COMMAND, Key::A);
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

/// The selection bar in the head's `row` (module doc).
pub(super) fn bar(ui: &mut Ui, row: Rect, page: &mut Page<'_>) {
    let count = page.state.selection.len();
    let palette = theme::palette(ui.ctx());
    let order = page.order();
    let chosen: Vec<ClipId> = page.state.selection.in_order(&order).collect();
    let is_all_starred = !chosen.is_empty()
        && chosen
            .iter()
            .all(|&clip| page.model.entry(clip).is_some_and(|entry| entry.sidecar.favourite));
    let star_name = if is_all_starred {
        t!("select.unstar_name", count)
    } else {
        t!("select.star_name", count)
    };
    let delete_name = t!("select.delete_name", count);
    let target = page.places.map(|places| {
        let (place, model) = (Place::ClipMenu, page.model);
        let is_saving = chosen.iter().any(|clip| model.is_pending(*clip));
        menu::Target { places, place, model, clips: &chosen, at: None, is_saving }
    });
    let added = target.as_ref().map(menu::Buttons::of);
    let asked = ui_widgets::within(ui, row, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
            let clear = Button::icon(icons::X, t!("select.clear_tip")).head();
            let clear = clear.named(t!("select.clear")).show(ui);
            let delete = Button::danger(t!("select.delete")).head().named(&delete_name).show(ui);
            let star = buttons::favourite(is_all_starred).head().named(&star_name).show(ui);
            let mut picked = None;
            // From the right, so the first one stands first.
            let own: Vec<_> = added.iter().flat_map(menu::Buttons::each).collect();
            for (index, words, own) in own.into_iter().rev() {
                let name = match count {
                    1 => words.name_of_one.clone(),
                    _ => counted(&words.name_of_many, count),
                };
                let name = if name.is_empty() { &words.label } else { &name };
                let button = Button::secondary(&words.label).tooltip(&words.hint).head();
                let icon = own.icon.as_ref().and_then(|icon| icons::Icon::named(&icon.0));
                let button = match icon {
                    Some(icon) => button.with_icon(icon),
                    None => button,
                };
                let button = button.named(name).show(ui);
                if button.clicked() {
                    picked = Some((index, (button.rect, Some(button.id))));
                }
            }
            let left = ui.min_rect().left();
            ((star.clicked(), delete.clicked(), clear.clicked()), picked, left)
        })
        .inner
    });
    let ((star, delete, clear), picked, left) = asked;
    let room = Rect::from_min_max(
        row.min,
        egui::pos2((left - row.height() / 2.0).max(row.left()), row.bottom()),
    );
    let text = t!("select.selected", count);
    let shown = (text.as_str(), TypeRole::Heading.font(), palette.text_primary);
    let response =
        elide::in_rect(ui, room, Id::unique("library selection count"), shown, Align::Min);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Heading);
        node.set_label(text.as_str());
    });
    if let (Some((index, owner)), Some(added), Some(target)) = (picked, &added, &target) {
        added.pick(target, index, owner);
    }
    if star {
        favourite(page, &chosen, !is_all_starred);
    }
    if delete && !chosen.is_empty() {
        page.state.confirming = Some(Confirming::new(chosen));
    }
    if clear {
        page.state.selection.clear();
    }
}
