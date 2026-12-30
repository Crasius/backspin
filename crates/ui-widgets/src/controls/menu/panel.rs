//! One menu panel drawn at its rect, the main menu or its sub menu: the frame, the head line,
//! the items with their values, shortcut, digit and caret, and the note line; and the words'
//! widths this frame that `layout` places them by.

use std::sync::Arc;

use egui::accesskit::Role;
use egui::{
    Align, Area, Color32, EventFilter, Galley, Id, Order, Rect, Response, ScrollArea, Sense,
    Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use ui_theme::keys::said;
use ui_theme::text;
use ui_theme::theme::fonts::TextWeight;
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, style};

use super::layout::{
    self, CAPTION_HEIGHT, CAPTION_TOP, CARET, HEAD_HEIGHT, HEAD_TOP, ICON_GAP, ITEM_HEIGHT,
    ITEM_PADDING, MENU_PADDING, NOTE_HEIGHT, Needs, Row, SEPARATOR_HEIGHT, Shape, Slots, Trailing,
};
use super::{DIGITS, Entry, Item, Menu, State, item_id};
use crate::controls::{buttons, chips};
use crate::elide;

/// What rounding can take of a width that fits.
const HAIR: f32 = 0.5;

/// One drawn menu panel: its items (focus id, enabled, entry), the row of each, what was
/// clicked and what the pointer is on.
pub(super) struct Drawn {
    pub(super) items: Vec<(Id, bool, usize)>,
    pub(super) rows: Vec<(usize, Rect)>,
    pub(super) clicked: Option<usize>,
    pub(super) pointed: Option<usize>,
}

impl Drawn {
    pub(super) fn row_of(&self, entry: usize) -> Option<Rect> {
        self.rows.iter().find(|(own, _)| *own == entry).map(|(_, row)| *row)
    }

    pub(super) fn position_of(&self, entry: usize) -> Option<usize> {
        self.items.iter().position(|(_, _, at)| *at == entry)
    }
}

/// A panel to draw: the main menu or its sub menu.
pub(super) struct Panel<'m, 'a> {
    pub(super) id: Id,
    pub(super) rect: Rect,
    pub(super) menu: &'m Menu<'a>,
    /// How high what it holds is: more than `rect` where that scrolls.
    pub(super) height: f32,
    pub(super) slots: Slots,
    /// The entry whose sub menu is open: it stays lit.
    pub(super) lit: Option<usize>,
    pub(super) focus: Option<usize>,
    /// The pointer only crosses it: no item lights up under it.
    pub(super) is_crossed: bool,
}

/// When an item stands on the raised fill, beside while it has the focus.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lit {
    UnderPointer,
    /// Its sub menu is open.
    Always,
    Never,
}

/// Draws one menu panel at its rect: the frame, and in it what it holds, which scrolls where that is
/// higher.
pub(super) fn panel(ui: &Ui, panel: &Panel<'_, '_>, opacity: f32) -> Drawn {
    let ctx = ui.ctx();
    let mut drawn = Drawn { items: Vec::new(), rows: Vec::new(), clicked: None, pointed: None };
    let rect = panel.rect;
    Area::new(panel.id).order(Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
        ui.multiply_opacity(opacity);
        let (frame, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
        ui.painter().add(style::popup_shape(&theme::palette(ctx), frame));
        if panel.height <= frame.height() {
            holds(ui, panel, frame, &mut drawn);
            return;
        }
        let mut inner = ui.new_child(UiBuilder::new().max_rect(frame.shrink2(vec2(0.0, 1.0))));
        let area = ScrollArea::vertical().id_salt("menu").auto_shrink(false);
        area.show(&mut inner, |ui| {
            let size = vec2(frame.width(), panel.height);
            let (own, _) = ui.allocate_exact_size(size, Sense::hover());
            holds(ui, panel, own, &mut drawn);
        });
    });
    drawn
}

/// Draws what the panel holds into `frame`, which is as high as that: the head line, the entries and
/// the note line.
fn holds(ui: &Ui, panel: &Panel<'_, '_>, frame: Rect, drawn: &mut Drawn) {
    let palette = theme::palette(ui.ctx());
    let (left, right) = (frame.left() + MENU_PADDING, frame.right() - MENU_PADDING);
    let mut top = frame.top() + MENU_PADDING;
    let small = TypeRole::Small.line_height();
    if let Some(words) = panel.menu.head {
        let line = Rect::from_min_max(
            pos2(left + ITEM_PADDING, top + HEAD_TOP),
            pos2(right - ITEM_PADDING, top + HEAD_TOP + small),
        );
        head_line(ui, panel.id, line, words, &palette);
        top += HEAD_HEIGHT;
    }
    for (index, entry) in panel.menu.entries.iter().enumerate() {
        match entry {
            Entry::Item(item) => {
                let row = Rect::from_min_max(pos2(left, top), pos2(right, top + ITEM_HEIGHT));
                top += ITEM_HEIGHT;
                one(ui, panel, (index, item, row), drawn);
            }
            Entry::Caption(words) => {
                let icon = if panel.slots.has_icons { icons::SIZE + ICON_GAP } else { 0.0 };
                let at = pos2(left + ITEM_PADDING + icon, top + CAPTION_TOP);
                let words = (*words, TypeRole::Small.font(), palette.text_secondary);
                let line = Rect::from_min_max(at, pos2(right - ITEM_PADDING, at.y + small));
                elide::in_rect(ui, line, item_id(panel.id, index), words, Align::Min);
                top += CAPTION_HEIGHT;
            }
            Entry::Separator => {
                let y = top + SEPARATOR_HEIGHT / 2.0;
                ui.painter().hline(left..=right, y, Stroke::new(1.0, palette.line));
                top += SEPARATOR_HEIGHT;
            }
        }
    }
    if let Some(note) = panel.menu.note {
        let line = Rect::from_min_max(
            pos2(left + ITEM_PADDING, top),
            pos2(right - ITEM_PADDING, top + NOTE_HEIGHT),
        );
        let words = (note, TypeRole::Small.font(), palette.text_faint);
        elide::in_rect(ui, line, panel.id.with("note"), words, Align::Min);
    }
}

/// The item `index` in its `row`, and what the user does with it.
fn one(
    ui: &Ui,
    panel: &Panel<'_, '_>,
    (index, item, row): (usize, &Item<'_>, Rect),
    drawn: &mut Drawn,
) {
    let lit = if panel.lit == Some(index) {
        Lit::Always
    } else if panel.is_crossed {
        Lit::Never
    } else {
        Lit::UnderPointer
    };
    let response = item_row(ui, (item_id(panel.id, index), row), item, (&panel.slots, lit));
    if panel.focus == Some(drawn.items.len()) {
        response.request_focus();
        response.scroll_to_me(None);
    }
    drawn.items.push((response.id, item.is_enabled, index));
    drawn.rows.push((index, row));
    if response.hovered() {
        drawn.pointed = Some(index);
    }
    if response.clicked() && item.is_enabled {
        drawn.clicked = Some(index);
    }
}

/// The head line's two words: what is taken on the left, the sound on the right.
fn head_line(ui: &Ui, id: Id, line: Rect, [left, right]: [&str; 2], palette: &Palette) {
    let font = TypeRole::Small.font();
    let ink = palette.text_secondary;
    let right_width = elide::width(ui, right, font.clone()).min(line.width() / 2.0);
    let (left_part, right_part) = line.split_left_right_at_x(line.right() - right_width);
    elide::in_rect(ui, left_part, id.with("head left"), (left, font.clone(), ink), Align::Min);
    elide::in_rect(ui, right_part, id.with("head right"), (right, font, ink), Align::Max);
}

/// Whether any item has an icon, so the menu keeps an icon column.
pub(super) fn has_icons(entries: &[Entry<'_>]) -> bool {
    entries.iter().any(|entry| matches!(entry, Entry::Item(item) if item.icon.is_some()))
}

/// The widths of `menu`'s words this frame, for `layout`.
pub(super) fn measure(ui: &Ui, menu: &Menu<'_>) -> Shape {
    let small = |words: &str| elide::width(ui, words, TypeRole::Small.font());
    let rows = menu
        .entries
        .iter()
        .map(|entry| match entry {
            Entry::Separator => Row::Separator,
            Entry::Caption(words) => Row::Caption(small(words)),
            Entry::Item(item) => Row::Item(Needs {
                label: elide::width(ui, item.label, TypeRole::Body.font()),
                columns: item.columns.map(|[first, second]| [small(first), small(second)]),
                shortcut: trailing_width(ui, item),
                digit: item
                    .digit
                    .and_then(digit_cap)
                    .map(|key| chips::key_hint_width(ui, key, TextWeight::Regular)),
                has_sub: item.sub.is_some(),
            }),
        })
        .collect();
    Shape {
        head: menu.head.map(|[left, right]| [small(left), small(right)]),
        rows,
        note: menu.note.map(small),
        has_icons: has_icons(&menu.entries),
    }
}

/// The width of the shortcut's place: the shortcut or the item's state.
fn trailing_width(ui: &Ui, item: &Item<'_>) -> Option<f32> {
    let small = |words: &str| elide::width(ui, words, TypeRole::Small.font());
    match item.state {
        Some(State::Busy(_)) => Some(icons::SIZE),
        Some(state) => Some(small(state.words())),
        None => item.shortcut.map(|keys| small(&said(keys))),
    }
}

pub(super) fn digit_cap(digit: u8) -> Option<&'static str> {
    DIGITS.get(usize::from(digit).checked_sub(1)?).copied()
}

fn item_row(
    ui: &Ui,
    (id, row): (Id, Rect),
    item: &Item<'_>,
    (slots, lit): (&Slots, Lit),
) -> Response {
    let palette = theme::palette(ui.ctx());
    let sense = if item.is_enabled { Sense::click() } else { Sense::hover() };
    let mut response = ui.interact(row, id, sense);
    let label_left =
        row.left() + ITEM_PADDING + if slots.has_icons { icons::SIZE + ICON_GAP } else { 0.0 };
    let trailing = layout::trailing(&needs(ui, item), slots);
    let room = row.right() - ITEM_PADDING - trailing.width - label_left;
    if let Some(whole) = cut(ui, item, room, slots) {
        response = response.on_hover_text(whole);
    }
    if let Some(why) = item.why {
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_description(why));
        response = response.on_hover_text(why);
    } else if let Some(state) = item.state {
        ui.ctx().accesskit_node_builder(response.id, |node| node.set_description(state.words()));
    } else if let Some(values) = item.columns {
        // Screen readers hear the values with the label; built only while accesskit runs.
        ui.ctx().accesskit_node_builder(response.id, |node| {
            let shown: Vec<&str> = values.into_iter().filter(|value| !value.is_empty()).collect();
            node.set_description(shown.join(", "));
        });
    }
    response.widget_info(|| match item.is_checked {
        Some(is_on) => {
            WidgetInfo::selected(Role::MenuItemCheckBox, item.is_enabled, is_on, item.label)
        }
        None => WidgetInfo::labeled(Role::MenuItem, item.is_enabled, item.label),
    });
    if response.has_focus() {
        // The menu moves between its items, opens and closes its sub menu and closes on Escape
        // itself; egui's own arrow navigation would leave the menu, and its Escape would drop the
        // focus first.
        let filter = EventFilter {
            vertical_arrows: true,
            horizontal_arrows: true,
            escape: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
    }
    let is_under = lit != Lit::Never && response.hovered();
    let lit = item.is_enabled && (lit == Lit::Always || is_under || response.has_focus());
    let fill = match (response.is_pointer_button_down_on(), lit) {
        (true, _) => palette.raise.blend(palette.pressed),
        (false, true) => palette.raise,
        (false, false) => egui::Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(row, tokens::RADIUS_SMALL, fill);
    let base = if item.is_danger { palette.error } else { palette.text_control };
    let color = if item.is_enabled { base } else { base.gamma_multiply(tokens::DISABLED_ALPHA) };
    if let Some(icon) = item.icon {
        let icon_center = pos2(row.left() + ITEM_PADDING + icons::SIZE / 2.0, row.center().y);
        crate::glyph::paint(ui, icon, icon_center, icons::SIZE, color);
    }
    let label = shown(ui, item.label, TypeRole::Body, color, room);
    ui.painter().galley(pos2(label_left, row.center().y - label.size().y / 2.0), label, color);
    trailing_parts(ui, (id, row), item, (slots, &trailing, lit));
    crate::focus::ring_inside(ui, &response, row, tokens::RADIUS_SMALL);
    response
}

/// What an item of a menu with its slots needs of them.
fn needs(ui: &Ui, item: &Item<'_>) -> Needs {
    Needs {
        columns: item.columns.map(|_| [0.0; 2]),
        shortcut: trailing_width(ui, item),
        digit: item.digit.map(|_| 0.0),
        has_sub: item.sub.is_some(),
        ..Needs::default()
    }
}

/// `words` in `role`, cut where they are longer than `room`. The width a menu is made for is their
/// own, which rounding can miss by a hair.
fn shown(ui: &Ui, words: &str, role: TypeRole, ink: Color32, room: f32) -> Arc<Galley> {
    let whole = text::line(ui, words, role.font(), ink, f32::INFINITY);
    if whole.size().x <= room + HAIR {
        return whole;
    }
    text::line(ui, words, role.font(), ink, room.max(0.0))
}

/// All an item says, where the menu has no `room` for its label or its values.
fn cut(ui: &Ui, item: &Item<'_>, room: f32, slots: &Slots) -> Option<String> {
    let is_cut =
        |words: &str, role: TypeRole, room: f32| elide::width(ui, words, role.font()) > room + HAIR;
    let values = item.columns.zip(slots.columns);
    let mut values = values.into_iter().flat_map(|(words, room)| words.into_iter().zip(room));
    if !is_cut(item.label, TypeRole::Body, room)
        && !values.any(|(words, room)| is_cut(words, TypeRole::Small, room))
    {
        return None;
    }
    let mut all = vec![item.label];
    all.extend(item.columns.into_iter().flatten().filter(|words| !words.is_empty()));
    Some(all.join("\n"))
}

/// The values, shortcut, digit and caret at the places `layout::trailing` gave them.
fn trailing_parts(
    ui: &Ui,
    (id, row): (Id, Rect),
    item: &Item<'_>,
    (slots, at, lit): (&Slots, &Trailing, bool),
) {
    let palette = theme::palette(ui.ctx());
    let end = row.right() - ITEM_PADDING;
    let small = |words: &str, (right, room): (f32, f32), ink| {
        let galley = shown(ui, words, TypeRole::Small, ink, room);
        let left_top = pos2(right - galley.size().x, row.center().y - galley.size().y / 2.0);
        ui.painter().galley(left_top, galley, ink);
    };
    if let (Some([first, second]), Some([first_at, second_at])) = (item.columns, at.columns) {
        let [first_room, second_room] = slots.columns.unwrap_or([f32::INFINITY; 2]);
        small(first, (end - first_at, first_room), palette.text_secondary);
        small(second, (end - second_at, second_room), palette.text_secondary);
    }
    if let (Some(state), Some(right)) = (item.state, at.shortcut) {
        match state {
            State::Word(words) => {
                small(words, (end - right, f32::INFINITY), palette.text_secondary);
            }
            State::Warning(words) => small(words, (end - right, f32::INFINITY), palette.warning),
            State::Busy(_) => {
                let center = pos2(end - right - icons::SIZE / 2.0, row.center().y);
                let slot = Rect::from_center_size(center, vec2(icons::SIZE, icons::SIZE));
                buttons::spinner(ui, id.with("busy"), slot, palette.text_secondary);
            }
        }
    } else if let (Some(key), Some(right)) = (item.shortcut, at.shortcut) {
        // The faint shortcut reads on the menu's fill, not on the lit item's (palette doc).
        let ink = if lit { palette.text_secondary } else { palette.text_faint };
        small(&said(key), (end - right, f32::INFINITY), ink);
    }
    if let (Some(key), Some(right), Some(slot)) =
        (item.digit.and_then(digit_cap), at.digit, slots.digit)
    {
        let left_center = pos2(end - right - slot, row.center().y);
        chips::paint_key_hint(ui, key, left_center, (false, TextWeight::Regular));
    }
    if let Some(right) = at.caret {
        let center = pos2(end - right - CARET / 2.0, row.center().y);
        crate::glyph::paint(ui, icons::CARET_RIGHT, center, CARET, palette.text_secondary);
    }
}
