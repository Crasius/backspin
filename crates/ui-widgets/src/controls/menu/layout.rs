//! The menu's geometry and keys as plain arithmetic on widths measured this frame (UL-03): the
//! menu's size, where its trailing parts stand, where it and its sub menu open, and which item a
//! digit picks. The drawing in the parent module measures the words and hands the numbers here.
//!
//! An item's row, left to right: the icon column (when any item has an icon), the label, the value
//! columns, the shortcut, the digit's key cap and the caret of a sub menu. The value columns and
//! the digit take one width for the whole menu, so the values of all presets stand in columns (`.v`
//! 62 and `.s` 56 at least); the shortcut and the caret take their own row's room, as the clip
//! menu's Export row does beside Play's Enter.

use egui::{Key, Pos2, Rect, Vec2, pos2, vec2};
use ui_theme::theme::icons;
use ui_theme::theme::tokens;

/// Height of an item and of a separator's band.
pub(super) const ITEM_HEIGHT: f32 = tokens::MENU_ITEM;
pub(super) const SEPARATOR_HEIGHT: f32 = 1.0 + 2.0 * tokens::MENU_PAD;
/// The head line (`.mhead`: 8 above, a 16 px line, 6 below) and the note line (`.mnote`: 6, 16, 6)
/// of the export menu.
pub(super) const HEAD_HEIGHT: f32 = tokens::SPACE_S + LINE + GAP_6;
pub(super) const NOTE_HEIGHT: f32 = GAP_6 + LINE + GAP_6;
/// The words over some of the items: 6 above, a 16 px line, 2 below.
pub(super) const CAPTION_HEIGHT: f32 = GAP_6 + LINE + 2.0;
pub(super) const CAPTION_TOP: f32 = GAP_6;
/// Above the head line's words.
pub(super) const HEAD_TOP: f32 = tokens::SPACE_S;
const LINE: f32 = 16.0;
const GAP_6: f32 = tokens::GAP_6;
/// From the menu's outer edge to its items: the 1 px edge and the 4 px inside it (`border-box`
/// with `padding: 4px; border: 1px`); and inside an item's ends.
pub(super) const MENU_PADDING: f32 = 1.0 + tokens::MENU_PAD;
pub(super) const ITEM_PADDING: f32 = tokens::GAP_10;
/// Between an icon and its label.
pub(super) const ICON_GAP: f32 = 10.0;
/// Between a label and a shortcut that follows it directly (the clip menu), and between any other
/// two parts of a row (`.mi`: `gap: 10px`).
const SHORTCUT_GAP: f32 = tokens::SPACE_XL;
const PART_GAP: f32 = tokens::GAP_10;
/// The value columns' least widths (`.v` 62, `.s` 56) and a menu with values at least 312 wide (the
/// export menu's preset list).
const COLUMN_MIN: [f32; 2] = [62.0, 56.0];
const VALUE_MENU_WIDTH: f32 = 312.0;
/// The sub menu's caret (`.ic.sm`, 12 px).
pub(super) const CARET: f32 = tokens::ICON_SMALL;
/// Between a menu and its owner, and the window edge every menu keeps; how far a sub menu lies over
/// its parent (4).
const OWNER_GAP: f32 = 4.0;
const WINDOW_MARGIN: f32 = tokens::SPACE_S;
const SUB_OVERLAP: f32 = 4.0;

/// The widths one item's parts take, measured this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Needs {
    pub label: f32,
    pub columns: Option<[f32; 2]>,
    pub shortcut: Option<f32>,
    pub digit: Option<f32>,
    pub has_sub: bool,
}

/// One row of a menu as measured: an item, a caption by its width, or a separator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Row {
    Item(Needs),
    Caption(f32),
    Separator,
}

/// The room every item of a menu shares: the icon column and the slots of the value columns and
/// the digit (module doc).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Slots {
    pub has_icons: bool,
    pub columns: Option<[f32; 2]>,
    pub digit: Option<f32>,
}

/// A whole menu as measured: the widths of its head line's two words and its note line, if
/// it has them, and its rows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shape {
    pub head: Option<[f32; 2]>,
    pub rows: Vec<Row>,
    pub note: Option<f32>,
    pub has_icons: bool,
}

/// Where one item's trailing parts stand, as distances of their right edges from the row's
/// right edge; `None` for a part the row has no slot for.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Trailing {
    pub columns: Option<[f32; 2]>,
    pub shortcut: Option<f32>,
    pub digit: Option<f32>,
    pub caret: Option<f32>,
    /// The room the parts take with their gaps, from the label's end to the row's padding.
    pub width: f32,
}

/// The shared slots of `rows`: each value column and the digit as wide as their widest item, the
/// columns at least their least widths.
pub(super) fn slots(rows: &[Row], has_icons: bool) -> Slots {
    let mut slots = Slots { has_icons, ..Slots::default() };
    for row in rows {
        let Row::Item(needs) = row else { continue };
        if let Some([first, second]) = needs.columns {
            let [least_first, least_second] = slots.columns.unwrap_or(COLUMN_MIN);
            slots.columns = Some([first.max(least_first), second.max(least_second)]);
        }
        if let Some(digit) = needs.digit {
            slots.digit = Some(slots.digit.map_or(digit, |widest| widest.max(digit)));
        }
    }
    slots
}

/// Where the trailing parts of an item with `needs` stand in a menu with `slots`: an item with
/// values or a digit takes the menu's slots for both, so its values line up with the others.
pub(super) fn trailing(needs: &Needs, slots: &Slots) -> Trailing {
    let in_columns = needs.columns.is_some() || needs.digit.is_some();
    // Right to left, each part's width; the label comes after the last.
    let parts = [
        needs.has_sub.then_some(CARET),
        if in_columns { slots.digit } else { None },
        needs.shortcut,
        if in_columns { slots.columns.map(|[_, second]| second) } else { None },
        if in_columns { slots.columns.map(|[first, _]| first) } else { None },
    ];
    let mut at = [None; 5];
    let mut right = 0.0;
    for (slot, width) in at.iter_mut().zip(parts) {
        let Some(width) = width else { continue };
        if right > 0.0 {
            right += PART_GAP;
        }
        *slot = Some(right);
        right += width;
    }
    // Before the first part: the clip menu's 24 before a shortcut that follows the label.
    let first = parts.iter().rposition(Option::is_some);
    let lead = match first {
        None => 0.0,
        Some(2) => SHORTCUT_GAP,
        Some(_) => PART_GAP,
    };
    let [caret, digit, shortcut, second, first_column] = at;
    Trailing {
        columns: first_column.zip(second).map(|(first, second)| [first, second]),
        shortcut,
        digit,
        caret,
        width: right + lead,
    }
}

/// The menu's size: its widest line and all rows, at least 232 wide (the clip menu), at least
/// 312 with value columns (the export menu).
pub(super) fn size(shape: &Shape) -> Vec2 {
    let slots = slots(&shape.rows, shape.has_icons);
    let icon = if shape.has_icons { icons::SIZE + ICON_GAP } else { 0.0 };
    let least = if slots.columns.is_some() { VALUE_MENU_WIDTH } else { tokens::MENU_WIDTH };
    let mut width: f32 = least - 2.0 * MENU_PADDING;
    let mut height = 2.0 * MENU_PADDING;
    if let Some([left, right]) = shape.head {
        width = width.max(2.0 * ITEM_PADDING + left + PART_GAP + right);
        height += HEAD_HEIGHT;
    }
    for row in &shape.rows {
        let (words, tall) = match row {
            Row::Item(needs) => (needs.label + trailing(needs, &slots).width, ITEM_HEIGHT),
            Row::Caption(words) => (*words, CAPTION_HEIGHT),
            Row::Separator => {
                height += SEPARATOR_HEIGHT;
                continue;
            }
        };
        width = width.max(2.0 * ITEM_PADDING + icon + words);
        height += tall;
    }
    if let Some(note) = shape.note {
        width = width.max(2.0 * ITEM_PADDING + note);
        height += NOTE_HEIGHT;
    }
    vec2(width + 2.0 * MENU_PADDING, height)
}

/// Where a menu opens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Anchor {
    Pointer(Pos2),
    Below(Rect),
}

/// The menu's rect for `anchor`: at the pointer, growing right and down, flipped to the left or
/// up where the window ends; below the owner with their right edges aligned, above it when there
/// is no room below. Always inside `window` less its margin.
pub(super) fn place(anchor: Anchor, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(WINDOW_MARGIN);
    let (x, y) = match anchor {
        Anchor::Pointer(at) => {
            let x = if at.x + size.x <= room.right() { at.x } else { at.x - size.x };
            let y = if at.y + size.y <= room.bottom() { at.y } else { at.y - size.y };
            (x, y)
        }
        Anchor::Below(owner) => {
            let below = owner.bottom() + OWNER_GAP;
            let y = if below + size.y <= room.bottom() {
                below
            } else {
                owner.top() - OWNER_GAP - size.y
            };
            (owner.right() - size.x, y)
        }
    };
    inside(Rect::from_min_size(pos2(x, y), size), room)
}

/// The sub menu's rect beside `parent`, the open menu: its first row level with `row`, the item
/// that opened it, over the parent's edge by 4; on the left where the window ends on the right.
/// Always inside `window` less its margin.
pub(super) fn place_sub(parent: Rect, row: Rect, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(WINDOW_MARGIN);
    let right = parent.right() - SUB_OVERLAP;
    let x =
        if right + size.x <= room.right() { right } else { parent.left() + SUB_OVERLAP - size.x };
    inside(Rect::from_min_size(pos2(x, row.top() - MENU_PADDING), size), room)
}

/// The size a menu that needs `size` opens with: no larger than there is room in `window`.
pub(super) fn within(size: Vec2, window: Rect) -> Vec2 {
    size.min(window.shrink(WINDOW_MARGIN).size())
}

/// Where a menu that opened at `rect` stands now: there, while `window` still has that place.
pub(super) fn kept(rect: Rect, window: Rect) -> Rect {
    let size = within(rect.size(), window);
    inside(Rect::from_min_size(rect.min, size), window.shrink(WINDOW_MARGIN))
}

/// The slots of a menu that is `width` wide and needs `needed`: where values came that it was not
/// opened for, their columns take what the longest label leaves, or half a row.
pub(super) fn fitted(shape: &Shape, needed: f32, width: f32) -> Slots {
    let slots = slots(&shape.rows, shape.has_icons);
    if needed <= width || slots.columns.is_none() {
        return slots;
    }
    let (mut label, mut widest, mut others) = (0.0_f32, [0.0_f32; 2], 0.0_f32);
    for row in &shape.rows {
        let Row::Item(needs) = row else { continue };
        let [first, second] = needs.columns.unwrap_or_default();
        widest = [widest[0].max(first), widest[1].max(second)];
        label = label.max(needs.label);
        // No room, but the gaps beside them.
        let bare = Slots { columns: slots.columns.map(|_| [f32::EPSILON; 2]), ..slots };
        others = others.max(trailing(needs, &bare).width);
    }
    let icon = if shape.has_icons { icons::SIZE + ICON_GAP } else { 0.0 };
    let row = width - 2.0 * (MENU_PADDING + ITEM_PADDING) - icon;
    let room = ((row - label).max(row / 2.0) - others).max(0.0);
    let first = widest[0].min(room / 2.0);
    Slots { columns: Some([first, widest[1].min(room - first)]), ..slots }
}

/// Whether a pointer that left an item at `from` is on its way to `sub`, the menu that item opened:
/// it is inside the triangle between them.
pub(super) fn is_on_the_way(from: Pos2, now: Pos2, sub: Rect) -> bool {
    let near = if from.x < sub.left() { sub.left() } else { sub.right() };
    let far = near - from.x;
    let part = (now.x - from.x) / far;
    // One that opened over its own item has no way to it.
    if sub.x_range().contains(from.x) || !(0.0..=1.0).contains(&part) || part == 0.0 {
        return false;
    }
    let edge = |y: f32| from.y + (y - from.y) * part;
    (edge(sub.top())..=edge(sub.bottom())).contains(&now.y)
}

fn inside(rect: Rect, room: Rect) -> Rect {
    let x = rect.left().min(room.right() - rect.width()).max(room.left());
    let y = rect.top().min(room.bottom() - rect.height()).max(room.top());
    Rect::from_min_size(pos2(x, y), rect.size())
}

/// The keys 1 to 9, the keys that pick a preset (0 picks nothing).
pub(super) const DIGIT_KEYS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

/// The digit a key stands for.
pub(super) fn digit_of(key: Key) -> Option<u8> {
    let at = DIGIT_KEYS.iter().position(|digit| *digit == key)?;
    u8::try_from(at + 1).ok()
}
