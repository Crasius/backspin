//! The multi-selection's page parts (`crate::logic::selection`): the keys that act on the whole
//! grid, and the selection bar that stands in the head while any clip is selected.
//!
//! - **Keys**, outside a text field and while no dialog or rename is open: Ctrl+A selects every
//!   clip shown, on the wall or by an add-on that has its place ([`rows::all`]), Escape clears the
//!   selection. While a tile's menu is open Escape closes that menu and the selection stays: the menu
//!   of a selected clip acts on the selection.
//! - **The bar** takes the head's row: the count ("3 clips selected") at the left where the title
//!   stood, and at the right the add-ons' buttons (Add to collection), the favourite star, Delete
//!   and Clear selection
//!   (the star is the one toggle every favourite shows, lit while every clip selected is a
//!   favourite; a click on a lit star takes them all out, else gives it to all; Delete is the
//!   danger button without an icon). Each action's name for a screen reader says how many clips it
//!   acts on ("Delete the 3 clips selected"). The menu of a selected clip acts on the selection
//!   too, and its keys with it (`super::menu`).

use backspin_contract::place::{Contribution, counted};
use bsp_groups::Row;
use bsp_i18n::t;
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Align, Id, Key, Layout, Modifiers, Rect, Ui};
use ui_theme::keys;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::Added;
use ui_view::menu::clips::Target;
use ui_view::menu::{Choice, Rests};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::elide;

use super::Page;
use super::added::{buttons as own, menu};
use super::card::rows;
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
    // Clips the user does not see are not picked.
    let grid = &page.state.grid;
    let has_row = grid.rows.iter().any(|row| page.derived.place(row.clip).is_some());
    let has_wall = !order.is_empty() && (has_row || !grid.drawn.is_empty());
    let (all, escape) = ui.input_mut(|input| {
        let all = has_wall && input.consume_key(Modifiers::COMMAND, Key::A);
        (all, has_selection && input.consume_key(Modifiers::NONE, Key::Escape))
    });
    if all {
        let all = rows::all(page, order);
        page.state.selection.all(&all);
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
    let picked = crate::ui::card::answer::picked(page);
    let (chosen, is_all_starred) = (&picked.clips, picked.said.is_all_starred);
    let star_name = if is_all_starred {
        t!("select.unstar_name", count)
    } else {
        t!("select.star_name", count)
    };
    let delete_name = t!("select.delete_name", count);
    let target = page.places.map(|places| picked.target(places));
    let asked = ui_widgets::within(ui, row, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
            let clear = Button::icon(icons::X, t!("select.clear_tip")).head();
            let clear = clear.named(t!("select.clear")).show(ui);
            let delete = Button::danger(t!("select.delete")).head().named(&delete_name).show(ui);
            let star = buttons::favourite(is_all_starred).head().named(&star_name).show(ui);
            let picked = target.as_ref().and_then(|target| added(ui, target));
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
    if let (Some((choice, owner)), Some(target)) = (picked, &target) {
        menu::choose((target.places, page.model), &choice, owner);
    }
    if star {
        favourite(page, chosen, !is_all_starred);
    }
    if delete && !chosen.is_empty() {
        page.state.confirming = Some(Confirming::new(chosen.clone(), page.model));
    }
    if clear {
        page.state.selection.clear();
    }
}

/// The add-ons' buttons in the bar, the first one leftmost: what the user picked, and on which.
fn added(ui: &mut Ui, target: &Target<'_>) -> Option<(Choice, (Rect, Option<Id>))> {
    let mut all = target.added();
    all.retain(|added| added.contribution.in_selection_bar.is_some());
    let mut picked = None;
    // From the right, so the first one stands first.
    for row in own::rows(&all, |_| true).into_iter().rev() {
        let (choice, button) = match &row {
            Row::One { what, .. } => {
                let own = &what.contribution;
                let clips = &target.clips;
                let button = button(ui, (own, &clips.rests(own)), clips.ids.len());
                (button.clicked().then(|| target.choice(what)), button)
            }
            Row::Group { word, icon, rows, .. } => {
                let button = own::with_icon(Button::secondary(word).head(), icon.as_ref());
                own::group(ui, button, rows, &|added: &Added| target.runs(added))
            }
        };
        picked = picked.or_else(|| Some((choice?, (button.rect, Some(button.id)))));
    }
    picked
}

/// The button of a contribution for a selection of `count` clips, resting as its line would.
fn button(
    ui: &mut Ui,
    (contribution, rests): (&Contribution, &Rests),
    count: usize,
) -> egui::Response {
    let words = contribution.in_selection_bar.clone().unwrap_or_default();
    let name = match count {
        1 => words.name_of_one.clone(),
        _ => counted(&words.name_of_many, count),
    };
    let name = if name.is_empty() { &words.label } else { &name };
    let button = Button::secondary(&words.label).tooltip(&words.hint).head();
    let button = own::with_icon(button, contribution.icon.as_ref()).named(name);
    let button = ui.add_enabled_ui(*rests == Rests::No, |ui| button.show(ui)).inner;
    match rests {
        Rests::Because(why) => button.on_disabled_hover_text(why),
        _ => button,
    }
}
