//! Rows to pick from while typing: an add-on's picker, and the list of a select with many choices.
//!
//! The rows are narrowed here, so typing never waits: those that start with the words first, then
//! those that hold them, each in the order given. Down goes from the field into the rows, Up from
//! the first one back. Space and a click switch a row; Enter in the field switches the first one on,
//! or makes the new one, and closes what the picker stands in. The picker is as high as all its rows
//! (at most [`MOST`]), narrowed or not, so nothing below it moves while the user types.

use backspin_contract::view::{Choice, Kind, Node, On, PickRow, Value};
use bsp_i18n::t;
use egui::{Area, Id, Key, Modifiers, Order, Rect, Response, ScrollArea, Sense, Ui, pos2, vec2};
use ui_theme::pointer;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{icons, style};
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::controls::options::{self, Lead, Look, ROW};
use ui_widgets::controls::toggles::Tri;

use crate::controls::state;
use crate::look;
use crate::painter::Drawer;

/// How wide a picker likes to be.
pub(crate) const WIDTH: f32 = 320.0;
/// The most rows shown at once; more scroll.
const MOST: usize = 9;
const HEADING: f32 = 26.0;
const FIELD_GAP: f32 = tokens::SPACE_XS;
/// The line before the offer to make a new one, with its room.
const LINE: f32 = 1.0 + 2.0 * tokens::MENU_PAD;

#[expect(clippy::cast_precision_loss, reason = "a few rows")]
fn rows_high(count: usize) -> f32 {
    count as f32 * ROW
}

/// The headings over `rows`: how often the group changes.
fn headings(rows: &[PickRow]) -> usize {
    let mut last = "";
    rows.iter()
        .filter(|row| {
            let is_new = row.group != last && !row.group.is_empty();
            last = &row.group;
            is_new
        })
        .count()
}

pub(crate) fn height(node: &Node) -> f32 {
    let Kind::Picker { rows, create, .. } = &node.kind else { return 0.0 };
    #[expect(clippy::cast_precision_loss, reason = "a few headings")]
    let all = rows_high(rows.len()) + headings(rows) as f32 * HEADING;
    // While a new name is offered it takes its place from the rows, which are fewer by then.
    let least = if create.is_some() { ROW + LINE + ROW } else { ROW };
    tokens::HEAD_CONTROL + FIELD_GAP + all.min(rows_high(MOST)).max(least)
}

/// The places of the names that fit `typed`, best first; all of them while nothing is typed.
fn fitting<'n>(typed: &str, names: impl Iterator<Item = &'n str>) -> Vec<usize> {
    let typed = typed.trim().to_lowercase();
    let names: Vec<String> = names.map(str::to_lowercase).collect();
    let mut first: Vec<usize> = Vec::new();
    let mut then = Vec::new();
    for (at, name) in names.iter().enumerate() {
        if name.starts_with(&typed) {
            first.push(at);
        } else if name.contains(&typed) {
            then.push(at);
        }
    }
    first.append(&mut then);
    first
}

/// The name to make when no row has it.
fn new_name<'t>(typed: &'t str, rows: &[PickRow]) -> Option<&'t str> {
    let typed = typed.trim();
    let is_known = rows.iter().any(|row| row.label.to_lowercase() == typed.to_lowercase());
    (!typed.is_empty() && !is_known).then_some(typed)
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let Kind::Picker { rows, placeholder, create, .. } = &node.kind else { return };
    let typed_id = id.with("typed");
    let mut typed = ui.data(|data| data.get_temp::<String>(typed_id)).unwrap_or_default();
    let field_rect = Rect::from_min_size(rect.min, vec2(rect.width(), tokens::HEAD_CONTROL));
    let field = ui_widgets::within(ui, field_rect, |ui| {
        field::search_field(ui, &mut typed, (placeholder, SearchLook::Header), rect.width())
    });
    let is_entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let fitting = fitting(&typed, rows.iter().map(|row| row.label.as_str()));
    let offer = create.as_ref().zip(new_name(&typed, rows));
    let foot = if offer.is_some() { LINE + ROW } else { 0.0 };
    let list = Rect::from_min_max(
        pos2(rect.left(), field_rect.bottom() + FIELD_GAP),
        pos2(rect.right(), rect.bottom() - foot),
    );
    let mut ids = Vec::new();
    ui_widgets::within(ui, list, |ui| {
        let area = ScrollArea::vertical().id_salt("rows").auto_shrink(false);
        area.show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let mut group = "";
            for row in fitting.iter().filter_map(|at| rows.get(*at)) {
                if typed.trim().is_empty() && row.group != group {
                    group = &row.group;
                    heading(d, ui, group);
                }
                ids.push(pick_row(d, ui, node, id, row));
            }
        });
    });
    let mut has_made = false;
    if let Some((offer, name)) = offer {
        // Under the last row, or at the foot when the rows fill the picker.
        let below = (list.top() + rows_high(fitting.len())).min(list.bottom());
        let line = below + LINE / 2.0;
        if !fitting.is_empty() {
            let edge = egui::Stroke::new(1.0, d.palette.line);
            ui.painter().hline(rect.x_range(), line.round() + 0.5, edge);
        }
        let place = pos2(rect.left(), below + LINE);
        let place = Rect::from_min_size(place, vec2(rect.width(), ROW));
        let label = offer.label.replace("{name}", name);
        let look = Look { lead: Lead::Icon(icons::PLUS), icon: None, label: &label, tail: "" };
        let response = options::row(ui, (id.with("create"), place), &look);
        ids.push(response.id);
        if response.clicked() || is_entered {
            d.act(node, On::Create, Value::Text(name.to_owned()));
            has_made = true;
        }
    } else if is_entered
        && let Some(first) = fitting.first().and_then(|at| rows.get(*at))
        && !typed.trim().is_empty()
    {
        switch(d, ui, node, id, (first, true));
    }
    crate::controls::field::walk(ui, &field, &ids);
    if has_made {
        typed.clear();
    }
    ui.data_mut(|data| data.insert_temp(typed_id, typed));
    if is_entered {
        d.painter.parts.close();
    }
}

fn heading(d: &Drawer<'_, '_>, ui: &mut Ui, words: &str) {
    if words.is_empty() {
        return;
    }
    let size = vec2(ui.available_width(), HEADING);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let ink = d.palette.text_secondary;
    let room = rect.width() - 2.0 * tokens::GAP_10;
    let galley = text::line(ui, words, TypeRole::Section.font(), ink, room);
    let at = pos2(rect.left() + tokens::GAP_10, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
}

/// One row; its id, for the arrows.
fn pick_row(d: &Drawer<'_, '_>, ui: &mut Ui, node: &Node, id: Id, row: &PickRow) -> Id {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let row_id = id.with(("row", &row.key));
    let now = state::shown(ui, row_id, &row.is_on, d.answers);
    let tick = match now {
        Some(true) => Tri::On,
        Some(false) => Tri::Off,
        None => Tri::Mixed,
    };
    let icon = row.icon.as_ref().map(look::icon);
    let look = Look { lead: Lead::Check(tick), icon, label: &row.label, tail: &row.detail };
    let response = options::row(ui, (row_id, rect), &look);
    if response.clicked() {
        switch(d, ui, node, id, (row, now != Some(true)));
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    row_id
}

fn switch(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id, (row, is_on): (&PickRow, bool)) {
    state::changed(ui, id.with(("row", &row.key)), (&row.is_on, Some(is_on)), d.answers);
    d.act(node, On::Pick, Value::Picked { key: row.key.clone(), is_on });
}

/// What a select's open list with a field holds.
#[derive(Clone, Default)]
struct Open {
    typed: String,
    is_new: bool,
}

/// The list of a select with many choices, below `owner`: a field to narrow it and one row for
/// each. The place of the choice the user made.
pub(crate) fn choose_long(
    ui: &Ui,
    owner: &Response,
    choices: &[Choice],
    chosen: usize,
) -> Option<usize> {
    let id = owner.id.with("choices");
    let open = ui.data(|data| data.get_temp::<Open>(id));
    if owner.clicked() {
        ui.data_mut(|data| {
            if open.is_some() {
                data.remove::<Open>(id);
            } else {
                data.insert_temp(id, Open { is_new: true, ..Open::default() });
            }
        });
        ui.ctx().request_repaint();
        return None;
    }
    let mut open = open?;
    let ctx = ui.ctx();
    let pad = 1.0 + tokens::MENU_PAD;
    let high = tokens::HEAD_CONTROL + FIELD_GAP + rows_high(MOST) + 2.0 * pad;
    let size = vec2(owner.rect.width().max(tokens::MENU_WIDTH), high);
    let frame = crate::controls::field::below(owner.rect, size, ctx.content_rect());
    let mut picked = None;
    Area::new(id).order(Order::Foreground).fixed_pos(frame.min).show(ctx, |ui| {
        let (frame, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().add(style::popup_shape(&ui_theme::theme::palette(ui.ctx()), frame));
        let inner = frame.shrink(pad);
        ui_widgets::within(ui, inner, |ui| {
            picked = choices_in(ui, id, &mut open, (choices, chosen));
        });
    });
    let is_escaped = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    let is_closed =
        picked.is_some() || is_escaped || pointer::closes_popup(ctx, frame, Some(owner.rect));
    ui.data_mut(|data| {
        if is_closed {
            data.remove::<Open>(id);
        } else {
            data.insert_temp(id, open);
        }
    });
    if is_closed {
        owner.request_focus();
    }
    picked
}

fn choices_in(
    ui: &mut Ui,
    id: Id,
    open: &mut Open,
    (choices, chosen): (&[Choice], usize),
) -> Option<usize> {
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let look = (t!("picker.search"), SearchLook::Header);
    let field = field::search_field(ui, &mut open.typed, look, ui.available_width());
    let is_new = std::mem::take(&mut open.is_new);
    if is_new {
        field.request_focus();
    }
    let is_entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let fitting = fitting(&open.typed, choices.iter().map(|choice| choice.label.as_str()));
    ui.add_space(FIELD_GAP);
    let mut picked = is_entered.then(|| fitting.first().copied()).flatten();
    let mut ids = Vec::new();
    let area = ScrollArea::vertical().id_salt("choices").auto_shrink(false);
    area.show(ui, |ui| {
        for at in &fitting {
            let Some(choice) = choices.get(*at) else { continue };
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            let row = Look {
                lead: Lead::Chosen(*at == chosen),
                icon: choice.icon.as_ref().map(look::icon),
                label: &choice.label,
                tail: &choice.hint,
            };
            let response = options::row(ui, (id.with(at), rect), &row);
            if response.clicked() {
                picked = Some(*at);
            }
            if (is_new && *at == chosen) || response.gained_focus() {
                response.scroll_to_me(None);
            }
            ids.push(response.id);
        }
    });
    crate::controls::field::walk(ui, &field, &ids);
    picked
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::PickRow;

    use super::{fitting, new_name};

    #[test]
    fn rows_that_start_with_the_words_come_first() {
        let names = ["Best aces", "Aces", "Clutches", "Ace of the day"];
        assert_eq!(fitting("ace", names.into_iter()), [1, 3, 0]);
        assert_eq!(fitting("  ", names.into_iter()), [0, 1, 2, 3], "all while nothing is typed");
        assert_eq!(fitting("montage", names.into_iter()), [0_usize; 0]);
    }

    #[test]
    fn only_a_name_no_row_has_can_be_made() {
        let rows = [PickRow { label: "Aces".into(), ..PickRow::default() }];
        assert_eq!(new_name(" Clutches ", &rows), Some("Clutches"));
        assert_eq!(new_name("aces", &rows), None);
        assert_eq!(new_name("  ", &rows), None);
    }
}
