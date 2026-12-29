//! Rows to pick from ([`Kind::Picker`]): under a field that narrows them while the user types, or
//! alone. What stands there for what is typed is `items`.
//!
//! - **The keyboard is in the field** from the start, or on the first row without one, where the
//!   picker opens in a small dialog. Down goes from the field into the rows, Up from the first one
//!   back; without a field the rows are a ring.
//! - **Enter in the field** makes the new one when it is offered, else switches the first row on,
//!   and closes what the picker stands in. On a row under a field Space switches it and Enter
//!   switches it and closes; a click switches it.
//! - **As high as what it shows**: nothing stands below it that could move. Only a picker that says
//!   no number of rows ([`Own::most`]) scrolls after [`MOST`] of them.

mod items;

use backspin_contract::place::Place;
use backspin_contract::view::{Count, Kind, Node, On, PickRow, Value};
use egui::accesskit::Role;
use egui::{
    Id, Key, Modifiers, Rect, Response, ScrollArea, Sense, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::field::{self, SearchLook};
use ui_widgets::controls::options::{self, Lead, Look, ROW, Step};
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::controls::toggles::Tri;
use ui_widgets::{focus, glyph};

pub(super) use self::items::fitting;
use self::items::{Item, Own};
use crate::controls::state;
use crate::look;
use crate::painter::Drawer;

/// How wide a picker likes to be.
pub(crate) const WIDTH: f32 = 320.0;
/// The most rows shown at once where the picker names no number; more scroll.
const MOST: f32 = 9.0;
const FIELD_GAP: f32 = tokens::SPACE_XS;
/// The squares of a row's number, and what stands beside them and beside choices.
const STEP: f32 = 24.0;
const STEP_PAD: f32 = 2.0;
const CHOICES_PAD: f32 = 6.0;
const CHOICES_HIGH: f32 = 28.0;

/// What a picker keeps while it is on the screen.
#[derive(Clone, Default)]
struct Held {
    typed: String,
    /// What takes the keyboard when it is drawn next.
    focus: Option<Step>,
    drawn_in: u64,
}

fn held_id(id: Id) -> Id {
    id.with("held")
}

fn typed(ui: &Ui, id: Id) -> String {
    ui.data(|data| data.get_temp::<Held>(held_id(id))).unwrap_or_default().typed
}

fn own(node: &Node) -> Option<Own<'_>> {
    let Kind::Picker { rows, placeholder, create, most, is_one } = &node.kind else { return None };
    let most = if *most == 0 { usize::MAX } else { *most as usize };
    Some(Own { rows, placeholder, create: create.as_ref(), most, is_one: *is_one })
}

fn field_high(own: &Own<'_>) -> f32 {
    if own.has_field() { tokens::HEAD_CONTROL + FIELD_GAP } else { 0.0 }
}

fn items_high(own: &Own<'_>, items: &[Item<'_>]) -> f32 {
    items.iter().map(|item| item.height(own.has_field())).sum()
}

pub(crate) fn height(ui: &Ui, node: &Node, id: Id) -> f32 {
    let Some(own) = own(node) else { return 0.0 };
    let all = items_high(&own, &items::items(&own, &typed(ui, id)));
    let most = if own.has_field() && own.most == usize::MAX { MOST * ROW } else { f32::INFINITY };
    field_high(&own) + all.min(most)
}

/// What the user did in this pass.
#[derive(Default)]
struct Drawn<'d> {
    /// The rows the arrows walk.
    ids: Vec<Id>,
    picked: Option<&'d PickRow>,
    is_made: bool,
    is_done: bool,
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let Some(own) = own(node) else { return };
    let pass = ui.ctx().cumulative_pass_nr();
    let held = ui.data(|data| data.get_temp::<Held>(held_id(id)));
    let mut held = held.filter(|held| held.drawn_in + 1 >= pass).unwrap_or_else(|| {
        let first = if own.has_field() { Step::Field } else { Step::Row(0) };
        let is_opened = d.added.contribution.place == Place::Sheet;
        Held { focus: is_opened.then_some(first), ..Held::default() }
    });
    held.drawn_in = pass;
    let mut drawn = Drawn::default();
    let field = own.has_field().then(|| {
        let place = Rect::from_min_size(rect.min, vec2(rect.width(), tokens::HEAD_CONTROL));
        let look = (own.placeholder, SearchLook::Header);
        ui_widgets::within(ui, place, |ui| {
            field::search_field(ui, &mut held.typed, look, rect.width())
        })
    });
    if held.focus == Some(Step::Field)
        && let Some(field) = &field
    {
        field.request_focus();
        held.focus = None;
    }
    let is_entered = field
        .as_ref()
        .is_some_and(|field| field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)));
    let items = items::items(&own, &held.typed);
    let list = rect.with_min_y(rect.top() + field_high(&own));
    let is_low = items_high(&own, &items) > list.height() + 0.5;
    ui_widgets::within(ui, list, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut all = |ui: &mut Ui| {
            for item in &items {
                part(d, ui, (node, id), (&own, item), (&mut held.focus, &mut drawn));
            }
        };
        if is_low {
            ScrollArea::vertical().id_salt("rows").auto_shrink(false).show(ui, all);
        } else {
            all(ui);
        }
    });
    if is_entered {
        match items.iter().rev().find(|item| !matches!(item, Item::Line)) {
            Some(Item::Create(..)) => drawn.is_made = true,
            _ => drawn.picked = first_row(&items),
        }
        drawn.is_done = true;
    }
    walk(ui, field.as_ref(), &drawn.ids, &mut held);
    if let Some(row) = drawn.picked {
        switch(d, ui, node, id, row);
        drawn.is_done |= own.is_one;
    }
    if drawn.is_made {
        d.act(node, On::Create, Value::Text(held.typed.trim().to_owned()));
        held.typed.clear();
        drawn.is_done = true;
    }
    ui.data_mut(|data| data.insert_temp(held_id(id), held));
    if drawn.is_done {
        d.painter.parts.close();
    }
}

fn first_row<'d>(items: &[Item<'d>]) -> Option<&'d PickRow> {
    items.iter().find_map(|item| match item {
        Item::Row(row) => Some(*row),
        _ => None,
    })
}

/// The arrows (module doc).
fn walk(ui: &Ui, field: Option<&Response>, ids: &[Id], held: &mut Held) {
    let ctx = ui.ctx();
    let step = match field {
        Some(field) if field.has_focus() => {
            let is_down = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowDown));
            (is_down && !ids.is_empty()).then_some(Step::Row(0))
        }
        _ => options::arrows(ctx, ids, field.is_some()),
    };
    if step.is_some() {
        held.focus = step;
        focus::use_keyboard(ctx);
        ctx.request_repaint();
    }
}

/// Draws one part below the last one.
fn part<'d>(
    d: &Drawer<'d, '_>,
    ui: &mut Ui,
    (node, id): (&'d Node, Id),
    (own, item): (&Own<'d>, &Item<'d>),
    (focus, drawn): (&mut Option<Step>, &mut Drawn<'d>),
) {
    let size = vec2(ui.available_width(), item.height(own.has_field()));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = match item {
        Item::Heading(words) => return options::heading(ui, rect, words),
        Item::Line => return options::line(ui, rect),
        Item::Choices(row) => return choices(d, ui, (node, id), rect, row),
        Item::Row(row) => {
            let response = pick_row(d, ui, (node, id), rect, row);
            let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            let is_keyed = own.has_field() && response.has_focus();
            let is_spaced = is_keyed && pressed(Key::Space);
            let is_entered = is_keyed && pressed(Key::Enter);
            if response.clicked() || is_spaced || is_entered {
                drawn.picked = Some(row);
            }
            drawn.is_done |= is_entered;
            response
        }
        Item::Create(name, create) => {
            let label = create.label.replace("{name}", name);
            let look = Look { lead: Lead::Icon(icons::PLUS), ..Look::plain(&label) };
            let response = options::row(ui, (id.with("create"), rect), &look);
            drawn.is_made |= response.clicked();
            if create.hint.is_empty() { response } else { response.on_hover_text(&create.hint) }
        }
    };
    if *focus == Some(Step::Row(drawn.ids.len())) {
        response.request_focus();
        *focus = None;
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    drawn.ids.push(response.id);
}

fn row_id(id: Id, row: &PickRow) -> Id {
    id.with(("row", &row.key))
}

fn pick_row(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    (node, id): (&Node, Id),
    rect: Rect,
    row: &PickRow,
) -> Response {
    let row_id = row_id(id, row);
    let icon = row.icon.as_ref().map(look::icon);
    let (lead, icon) = if row.is_action {
        (icon.map_or(Lead::None, Lead::Icon), None)
    } else {
        let tick = match state::shown(ui, row_id, &row.is_on, d.answers) {
            Some(true) => Tri::On,
            Some(false) => Tri::Off,
            None => Tri::Mixed,
        };
        (Lead::Check(tick), icon)
    };
    let mut place = rect;
    if row.count.is_some() {
        place.max.x -= 3.0 * STEP;
    }
    let look = Look {
        lead,
        icon,
        muted: &row.path,
        label: &row.label,
        tail: &row.detail,
        is_danger: row.is_danger,
    };
    let response = options::row(ui, (row_id, place), &look);
    if let Some(count) = &row.count {
        stepper(d, ui, (node, id), rect, (&row.key, count));
    }
    if row.hint.is_empty() { response } else { response.on_hover_text(&row.hint) }
}

/// The number of a row between the squares that make it less and more.
fn stepper(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    (node, id): (&Node, Id),
    rect: Rect,
    (key, count): (&str, &Count),
) {
    let palette = &d.palette;
    let own_id = id.with(("count", key));
    let now = state::shown(ui, own_id, &count.value, d.answers);
    let middle = pos2(rect.right() - STEP / 2.0 - STEP_PAD, rect.center().y);
    let plus = Rect::from_center_size(middle, vec2(STEP, STEP));
    let value = plus.translate(vec2(-STEP, 0.0));
    let minus = value.translate(vec2(-STEP, 0.0));
    let ink = palette.text_strong;
    let words = text::line(ui, &now.to_string(), TypeRole::Control.font(), ink, STEP);
    ui.painter().galley(value.center() - words.size() / 2.0, words, ink);
    for (rect, icon, name, next) in [
        (minus, icons::MINUS, &count.fewer, now.saturating_sub(1).max(count.least)),
        (plus, icons::PLUS, &count.more, now.saturating_add(1)),
    ] {
        let response = ui.interact(rect, own_id.with(icon), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        if response.hovered() {
            ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, palette.hover);
        }
        glyph::paint(ui, icon, rect.center(), tokens::ICON_SMALL, palette.text_control);
        focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
        if response.clicked() && next != now {
            state::changed(ui, own_id, (&count.value, next), d.answers);
            d.act(node, On::Set, Value::Set { key: key.to_owned(), value: next });
        }
    }
}

/// The words of a row and its choices side by side.
fn choices(d: &Drawer<'_, '_>, ui: &mut Ui, (node, id): (&Node, Id), rect: Rect, row: &PickRow) {
    options::heading(ui, rect, &row.label);
    let own_id = id.with(("choices", &row.key));
    let theirs = row.chosen as usize;
    let mut now = state::shown(ui, own_id, &theirs, d.answers);
    let labels: Vec<&str> = row.choices.iter().map(String::as_str).collect();
    let width = tabs::segmented_width(ui, Segments::Toolbar, &labels, now);
    let middle = pos2(rect.right() - width / 2.0 - CHOICES_PAD, rect.center().y);
    let place = Rect::from_center_size(middle, vec2(width, CHOICES_HIGH));
    let is_changed = ui_widgets::within(ui, place, |ui| {
        tabs::segmented(ui, Segments::Toolbar, &labels, &mut now)
    });
    if is_changed {
        state::changed(ui, own_id, (&theirs, now), d.answers);
        let value = u32::try_from(now).unwrap_or(u32::MAX);
        d.act(node, On::Set, Value::Set { key: row.key.clone(), value });
    }
}

/// Switches a row: on, when it is not on for all.
fn switch(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, id: Id, row: &PickRow) {
    let row_id = row_id(id, row);
    let is_on = state::shown(ui, row_id, &row.is_on, d.answers) != Some(true);
    if !row.is_action {
        state::changed(ui, row_id, (&row.is_on, Some(is_on)), d.answers);
    }
    d.act(node, On::Pick, Value::Picked { key: row.key.clone(), is_on });
}
