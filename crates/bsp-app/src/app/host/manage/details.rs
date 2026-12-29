//! One add-on's page, a click away from the list: what it is for, its settings, what it adds with
//! a switch for each piece, what it may do with the reason it gives and a switch, what it needs
//! right now, and the way to take it out.
//!
//! - **The head** has the way back to the list, the add-on's name and its switch.
//! - **Off** it reads as what it would add and what it would be allowed to: the same lines without
//!   switches, so the user knows before switching it on.
//! - A page the add-on brings into the settings is a line with "Open" under its settings.
//! - A hidden piece is kept by the app ([`crate::app::ui_state::UiState::hidden_pieces`]); a
//!   permission by the host.

use backspin_contract::link::{AddonState, Condition};
use backspin_contract::place::{Contribution, Place};
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::form::Drafts;
use ui_view::looks;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::toggles::{switch, switch_disabled};
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{self, Rows, card};
use ui_widgets::{focus, glyph};

use super::list::{self, Asked};
use super::{sentences, values};
use crate::app::host::line::State;

/// The gap between the back arrow and its word.
const BACK_GAP: f32 = tokens::GAP_6;

/// What the page head's row did.
pub enum Head {
    Back,
    Asked(Asked),
}

/// The page head's row: the way back, the name and the switch.
pub fn head(ui: &mut Ui, addon: Option<&AddonState>) -> Option<Head> {
    let mut did = back(ui).then_some(Head::Back);
    let addon = addon?;
    let (id, name) = (&addon.package.id, addon.package.name.as_str());
    ui.add_space(tokens::SPACE_XS);
    let row = ui.available_rect_before_wrap();
    let layout = Layout::right_to_left(Align::Center);
    let mut end = ui.new_child(UiBuilder::new().max_rect(row).layout(layout));
    if matches!(addon.condition, Condition::Cannot(_)) {
        switch_disabled(&mut end, false, name);
    } else {
        let mut is_on = addon.is_on;
        if switch(&mut end, &mut is_on, name).changed() {
            did = Some(Head::Asked(Asked::Switch(id.clone(), is_on)));
        }
    }
    let room = row.with_max_x(end.min_rect().left() - tokens::HEAD_GAP);
    let layout = Layout::left_to_right(Align::Center);
    let mut title = ui.new_child(UiBuilder::new().max_rect(room).layout(layout));
    panel::head_title(&mut title, name);
    ui.advance_cursor_after_rect(row);
    did
}

/// "Add-ons" with its arrow; whether it was clicked.
fn back(ui: &mut Ui) -> bool {
    let palette = theme::palette(ui.ctx());
    let to = list::TITLE.get();
    let ink = palette.text_secondary;
    let words = text::line(ui, to, TypeRole::Field.font(), ink, f32::INFINITY);
    let size = vec2(tokens::ICON + BACK_GAP + words.size().x, tokens::HEAD_CONTROL);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let name = t!("addon.back");
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, name));
    let ink = if response.hovered() { palette.text_primary } else { ink };
    let center = pos2(rect.left() + tokens::ICON / 2.0, rect.center().y);
    glyph::paint(ui, icons::CARET_LEFT, center, tokens::ICON, ink);
    let at = pos2(rect.left() + tokens::ICON + BACK_GAP, rect.center().y - words.size().y / 2.0);
    ui.painter().galley_with_override_text_color(at, words, ink);
    focus::ring_control(ui, &response, rect);
    response.clicked()
}

/// Draws the page of `addon` into `ui`; `hidden` are the pieces the user hid.
pub fn show(
    ui: &mut Ui,
    addon: Option<&AddonState>,
    (hidden, state): (&[String], &State),
    drafts: &mut Drafts,
) -> Option<Asked> {
    let Some(addon) = addon else {
        // The list has not come yet, or the add-on was taken out.
        return matches!(state, State::Down(_)).then_some(Asked::StartHost);
    };
    let mut asked = None;
    frame::area("add-on").id_salt(&addon.package.id).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        lead(ui, addon);
        ui.add_space(frame::LINE_GAP);
        if sentences::trouble(addon).is_some() {
            asked = list::trouble_card(ui, addon);
            ui.add_space(frame::LINE_GAP);
        }
        if addon.is_on && addon.package.setup.theme.is_some() {
            card(ui, None, |ui, rows| {
                let words = (t!("addon.colours"), Some(t!("addon.colours_where")));
                if rows
                    .setting(ui, words, |ui| Button::secondary(t!("addon.open")).show(ui).clicked())
                {
                    asked = Some(Asked::Colours);
                }
            });
        }
        columns(ui, addon, hidden, drafts, &mut asked);
        ui.add_space(frame::LINE_GAP);
        if let Some(picked) = foot(ui, addon) {
            asked = Some(picked);
        }
    });
    asked
}

/// What it is for, in the large type of a page's first line, and who made it.
fn lead(ui: &mut Ui, addon: &AddonState) {
    let palette = theme::palette(ui.ctx());
    let mut line = |words: &str, role: TypeRole, ink| {
        let look = (role.font(), ink);
        let width = ui.available_width();
        let galley = text::wrapped(ui, words, look, (width, usize::MAX, Align::LEFT));
        let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
        ui.painter().galley(rect.min, galley, ink);
    };
    line(&addon.package.description, TypeRole::Field, palette.text_strong);
    if !addon.is_ours && !addon.package.author.is_empty() {
        ui.add_space(tokens::SPACE_XS);
        let palette = theme::palette(ui.ctx());
        let by = t!("addon.by", author = &addon.package.author);
        let look = (TypeRole::Small.font(), palette.text_secondary);
        let width = ui.available_width();
        let galley = text::wrapped(ui, &by, look, (width, 1, Align::LEFT));
        let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &by));
        ui.painter().galley(rect.min, galley, palette.text_secondary);
    }
}

fn columns(
    ui: &mut Ui,
    addon: &AddonState,
    hidden: &[String],
    drafts: &mut Drafts,
    asked: &mut Option<Asked>,
) {
    let setup = &addon.package.setup;
    let mut pieces: Vec<Vec<&Contribution>> = Vec::new();
    for own in setup.contributions.iter().filter(|own| is_told(own)) {
        // The same thing for two games is one thing to the user.
        let is_same = |all: &&mut Vec<&Contribution>| {
            !own.title.is_empty() && (&all[0].title, &all[0].place) == (&own.title, &own.place)
        };
        match pieces.iter_mut().find(is_same) {
            Some(same) => same.push(own),
            None => pieces.push(vec![own]),
        }
    }
    let pages: Vec<&Contribution> =
        setup.contributions.iter().filter(|own| own.place == Place::Settings).collect();
    let has_settings = addon.is_on && !(setup.settings.is_empty() && pages.is_empty());
    let may = |ui: &mut Ui, asked: &mut Option<Asked>| {
        if !setup.permissions.is_empty() {
            panel::group_title(ui, t!("addon.may.title"));
            card(ui, None, |ui, rows| permissions(ui, rows, addon, asked));
        }
    };
    let adds = |ui: &mut Ui, asked: &mut Option<Asked>| {
        if !pieces.is_empty() || setup.look.is_some() {
            panel::group_title(ui, t!("addon.adds"));
            card(ui, None, |ui, rows| {
                for piece in &pieces {
                    piece_row(ui, rows, addon, piece, hidden, asked);
                }
                if setup.look.is_some() {
                    look_row(ui, rows, addon, hidden, asked);
                }
            });
        }
    };
    let has_adds = !pieces.is_empty() || setup.look.is_some();
    let has_may = !setup.permissions.is_empty();
    let mut state = (asked, drafts);
    if has_settings {
        let left = |ui: &mut Ui, (asked, drafts): &mut (&mut Option<Asked>, &mut Drafts)| {
            settings(ui, addon, &pages, drafts, asked);
        };
        let right = |ui: &mut Ui, (asked, _): &mut (&mut Option<Asked>, &mut Drafts)| {
            adds(ui, asked);
            if has_adds && has_may {
                ui.add_space(frame::LINE_GAP);
            }
            may(ui, asked);
        };
        let right = (has_adds || has_may).then_some(right);
        frame::columns(ui, &mut state, frame::CARD_MIN, left, right);
    } else if has_adds {
        let left = |ui: &mut Ui, state: &mut (&mut Option<Asked>, &mut Drafts)| adds(ui, state.0);
        let right = |ui: &mut Ui, state: &mut (&mut Option<Asked>, &mut Drafts)| may(ui, state.0);
        frame::columns(ui, &mut state, frame::CARD_MIN, left, has_may.then_some(right));
    } else {
        may(ui, state.0);
    }
}

/// Whether a piece is one the user would look for: a dialog it opens itself, its settings page and
/// its step of the first start are none.
fn is_told(piece: &Contribution) -> bool {
    !matches!(piece.place, Place::Sheet | Place::Settings | Place::FirstStart | Place::Region(_))
}

fn settings(
    ui: &mut Ui,
    addon: &AddonState,
    pages: &[&Contribution],
    drafts: &mut Drafts,
    asked: &mut Option<Asked>,
) {
    if !addon.package.setup.settings.is_empty()
        && let Some(changed) = values::show(ui, drafts, addon)
    {
        *asked = Some(Asked::Values(changed));
    }
    if pages.is_empty() {
        return;
    }
    if addon.package.setup.settings.is_empty() {
        panel::group_title(ui, t!("addon.settings"));
    } else {
        ui.add_space(tokens::SPACE_S);
    }
    card(ui, None, |ui, rows| {
        for page in pages {
            let title = if page.title.is_empty() { &addon.package.name } else { &page.title };
            let opens = rows.setting(ui, (title, None), |ui| {
                let named = t!("addon.open_of", name = title);
                Button::secondary(t!("addon.open")).named(&named).show(ui).clicked()
            });
            if opens {
                *asked = Some(Asked::Settings(addon.package.id.clone(), page.id.clone()));
            }
        }
    });
}

/// The key a hidden piece is kept under.
pub fn piece_key(addon: &str, piece: &str) -> String {
    format!("{addon}/{piece}")
}

fn piece_row(
    ui: &mut Ui,
    rows: &mut Rows,
    addon: &AddonState,
    same: &[&Contribution],
    hidden: &[String],
    asked: &mut Option<Asked>,
) {
    let (name, at) = sentences::piece(same[0]);
    let is_hidden = |own: &&Contribution| hidden.contains(&piece_key(&addon.package.id, &own.id));
    let mut shows = !same.iter().all(is_hidden);
    if told(ui, rows, addon.is_on, (name, at.unwrap_or_default()), &mut shows) {
        let pieces = same.iter().map(|own| own.id.clone()).collect();
        *asked = Some(Asked::Pieces(addon.package.id.clone(), pieces, shows));
    }
}

/// Whether its own surfaces wear its own colours (`ui_view::looks`).
fn look_row(
    ui: &mut Ui,
    rows: &mut Rows,
    addon: &AddonState,
    hidden: &[String],
    asked: &mut Option<Asked>,
) {
    let mut wears = !hidden.contains(&piece_key(&addon.package.id, looks::OWN));
    let words = (t!("addon.look"), t!("addon.look_where"));
    if told(ui, rows, addon.is_on, words, &mut wears) {
        let pieces = vec![looks::OWN.to_owned()];
        *asked = Some(Asked::Pieces(addon.package.id.clone(), pieces, wears));
    }
}

fn permissions(ui: &mut Ui, rows: &mut Rows, addon: &AddonState, asked: &mut Option<Asked>) {
    for wish in &addon.package.setup.permissions {
        let mut may = !addon.refused.contains(&wish.permission);
        let name = sentences::permission(addon, &wish.permission);
        let reason = sentences::reason(&wish.reason);
        if told(ui, rows, addon.is_on, (&name, &reason), &mut may) {
            let permission = wish.permission.clone();
            *asked = Some(Asked::Allow(addon.package.id.clone(), permission, may));
        }
    }
}

/// A line with a switch while the add-on is on; whether it was switched.
fn told(
    ui: &mut Ui,
    rows: &mut Rows,
    is_on: bool,
    (name, line): (&str, &str),
    value: &mut bool,
) -> bool {
    let (rect, has_line) = rows.part(ui, tokens::SETTINGS_ROW);
    let mut inner = panel::row_inner(rect, has_line);
    let mut switched = false;
    if is_on {
        let place = Rect::from_center_size(
            pos2(inner.right() - tokens::SWITCH.x / 2.0, inner.center().y),
            tokens::SWITCH,
        );
        switched = ui_widgets::within(ui, place, |ui| switch(ui, value, name).changed());
        inner.max.x = place.left() - tokens::SPACE_M;
    }
    let ink = theme::palette(ui.ctx()).text_secondary;
    list::two_lines(ui, inner, name, (line, ink));
    switched
}

/// What it needs, its version, and Remove for one that did not come with Backspin.
fn foot(ui: &mut Ui, addon: &AddonState) -> Option<Asked> {
    let palette = theme::palette(ui.ctx());
    let size = vec2(ui.available_width(), tokens::ROW_CONTROL);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let layout = Layout::right_to_left(Align::Center);
    let mut end = ui.new_child(UiBuilder::new().max_rect(rect).layout(layout));
    let removes = !addon.is_ours && Button::secondary(t!("addon.remove")).show(&mut end).clicked();
    let version = &addon.package.version;
    let words = if addon.package.has_code {
        t!("addon.foot", needs = sentences::needs(addon), version)
    } else {
        t!("addon.version", version)
    };
    let left = rect.left() + tokens::SPACE_XS;
    let room = (end.min_rect().left() - tokens::SPACE_M - left).max(0.0);
    let ink = palette.text_secondary;
    let galley = text::line(ui, &words, TypeRole::Small.font(), ink, room);
    let at = pos2(left, rect.center().y - galley.size().y / 2.0);
    let place = Rect::from_min_size(at, galley.size());
    let response = ui.interact(place, ui.scope_id().with("add-on foot"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
    if galley.elided {
        response.on_hover_text(&words);
    }
    ui.painter().galley(at, galley, ink);
    removes.then(|| Asked::Remove(addon.package.id.clone()))
}
