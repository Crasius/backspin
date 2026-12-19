//! The tray menu laid out. `crate::platform` puts it in a window and draws it with `Direct2D` and
//! `DirectWrite`; this module decides everything that needs no Windows call: where each row, icon,
//! text, key cap and switch sits in physical pixels at a display scale, which colour each part
//! takes, which row a point hits, where the highlight goes on a key, and where on the monitor the
//! menu opens.
//!
//! The numbers ([`metrics`], [`colours`]) have their one home here: `ui-theme` holds the app's
//! tokens, but it is an egui crate, and the recorder links no `ui-*` crate (that would bring egui
//! into the tray process; rule `rust`, Workspace). The colours are the dark palette's steps
//! (#1a1a1d surface, #4f8cff accent,
//! #f1f1f3 inverse).
//!
//! Sharp at every scale: each edge is rounded to a whole pixel from its position in DIPs, not
//! from its size, so rows never drift, and lines are whole pixels thick. The icons are the app's
//! own (`assets/ui-icons/`), drawn at exactly their pixel size (submodule `icons`).
//!
//! The highlight is one row, as in Windows' own menus: the pointer sets it and the keys move it;
//! it skips separators and dimmed rows, so a dimmed row can neither be highlighted nor chosen.

use super::{MenuCommand, MenuEntry, MenuItem};

mod board;
mod icons;

pub use board::{TextStyle, colours, metrics};
pub use icons::{IconParts, compose, document};

/// A rectangle in physical pixels, right and bottom exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    /// `width` by `height` at `left`, centred on the vertical middle of `self`.
    fn centred(self, left: i32, width: i32, height: i32) -> Self {
        let top = self.top + (self.height() - height) / 2;
        Self { left, top, right: left + width, bottom: top + height }
    }
}

/// One laid-out line of the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Item(ItemRow),
    /// The line's rectangle.
    Separator(Rect),
}

/// A command line and where its parts sit.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemRow {
    pub item: MenuItem,
    /// The whole row; the hover fill.
    pub rect: Rect,
    /// The icon's square.
    pub icon: Rect,
    /// Where the label goes: from its left edge to the trailing parts, the row's height; the
    /// text is centred on it vertically.
    pub text: Rect,
    pub key: Option<Rect>,
    pub switch: Option<Switch>,
}

/// A mode's switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub track: Rect,
    pub knob: Rect,
    pub on: bool,
}

impl ItemRow {
    pub fn text_colour(&self) -> u32 {
        if self.item.enabled { colours::TEXT } else { colours::FAINT }
    }

    pub fn icon_colour(&self) -> u32 {
        match (self.item.enabled, self.item.primary) {
            (false, _) => colours::FAINT,
            (true, true) => colours::TEXT,
            (true, false) => colours::MUTED,
        }
    }

    pub fn key_colour(&self) -> u32 {
        if self.item.enabled { colours::MUTED } else { colours::FAINT }
    }

    /// The switch's track colour and the opacity of track and knob.
    pub fn switch_paint(&self, switch: Switch) -> (u32, f32) {
        let colour = if switch.on { colours::ACCENT } else { colours::SWITCH_OFF };
        (colour, if self.item.enabled { 1.0 } else { colours::DIMMED_SWITCH })
    }

    pub fn style(&self) -> TextStyle {
        if self.item.primary { TextStyle::Primary } else { TextStyle::Label }
    }
}

/// What the window reports to the menu, in client pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuInput {
    Move {
        x: i32,
        y: i32,
    },
    /// The pointer left the window.
    Leave,
    /// A mouse button came up.
    Release {
        x: i32,
        y: i32,
    },
    Key(MenuKey),
    /// The window that holds the activation for the menu lost it: the user clicked elsewhere or
    /// switched away.
    Deactivated,
    /// Windows asks for the window's pixels.
    Paint,
}

/// The keys the menu answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    Home,
    End,
    /// Enter or Space.
    Choose,
    /// Escape or Alt.
    Close,
}

/// What the window does after an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuOutcome {
    Unchanged,
    Redraw,
    Close,
    /// The user chose this command; the menu closes.
    Chosen(MenuCommand),
}

/// The menu at one display scale.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    rows: Vec<Row>,
    width: i32,
    height: i32,
    scale: f32,
    highlight: Option<usize>,
}

impl Menu {
    /// Lays out `entries` at `scale` (the monitor's DPI / 96); `measure` gives a text's width in
    /// physical pixels in its style at that scale.
    pub fn new<E>(
        entries: &[MenuEntry],
        scale: f32,
        mut measure: impl FnMut(&str, TextStyle) -> Result<f32, E>,
    ) -> Result<Self, E> {
        let px = |dip: f32| round(dip * scale);
        let mut widths = Vec::with_capacity(entries.len());
        for entry in entries {
            let MenuEntry::Item(item) = entry else {
                widths.push((0, None));
                continue;
            };
            let style = if item.primary { TextStyle::Primary } else { TextStyle::Label };
            let label = round(measure(&item.label, style)?.ceil());
            let key = match &item.key {
                Some(key) => Some(round(measure(key, TextStyle::Key)?.ceil())),
                None => None,
            };
            widths.push((label, key));
        }
        let inset = metrics::LINE + metrics::PADDING;
        let content = entries.iter().zip(&widths).filter_map(|(entry, &(label, key))| {
            let MenuEntry::Item(item) = entry else { return None };
            let trail = trail_width(key, item.switch.is_some(), scale);
            let gap = if trail > 0 { px(metrics::COLUMN_GAP) } else { 0 };
            let fixed = px(2.0 * metrics::ROW_PADDING + metrics::ICON_COLUMN + metrics::COLUMN_GAP);
            Some(fixed + label + gap + trail)
        });
        let width = content.map(|row| row + 2 * px(inset)).fold(px(metrics::MIN_WIDTH), i32::max);
        let (left, right) = (px(inset), width - px(inset));
        let line = line_width(scale);
        let mut y = inset;
        let mut rows = Vec::with_capacity(entries.len());
        for (index, (entry, &(_, key))) in entries.iter().zip(&widths).enumerate() {
            if index > 0 {
                y += metrics::ROW_GAP;
            }
            match entry {
                MenuEntry::Item(item) => {
                    let rect =
                        Rect { left, top: px(y), right, bottom: px(y + metrics::ROW_HEIGHT) };
                    y += metrics::ROW_HEIGHT;
                    rows.push(Row::Item(item_row(item, rect, key, scale)));
                }
                MenuEntry::Separator => {
                    y += metrics::SEPARATOR_MARGIN;
                    let top = px(y);
                    let inset = px(metrics::SEPARATOR_INSET);
                    rows.push(Row::Separator(Rect {
                        left: left + inset,
                        top,
                        right: right - inset,
                        bottom: top + line,
                    }));
                    y += metrics::LINE + metrics::SEPARATOR_MARGIN;
                }
            }
        }
        let height = px(y + inset);
        Ok(Self { rows, width, height, scale, highlight: None })
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The width and height in physical pixels.
    pub fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The thickness of the menu's lines in pixels.
    pub fn line(&self) -> i32 {
        line_width(self.scale)
    }

    /// The highlighted row, an index into [`Self::rows`].
    pub fn highlight(&self) -> Option<usize> {
        self.highlight
    }

    /// Applies one input of the window (module doc).
    pub fn handle(&mut self, input: MenuInput) -> MenuOutcome {
        let highlight = match input {
            MenuInput::Paint => return MenuOutcome::Redraw,
            MenuInput::Deactivated | MenuInput::Key(MenuKey::Close) => return MenuOutcome::Close,
            MenuInput::Release { x, y } => {
                return self
                    .enabled_at(x, y)
                    .map_or(MenuOutcome::Unchanged, |index| self.chosen(index));
            }
            MenuInput::Key(MenuKey::Choose) => {
                return self.highlight.map_or(MenuOutcome::Unchanged, |index| self.chosen(index));
            }
            MenuInput::Move { x, y } => self.enabled_at(x, y),
            MenuInput::Leave => None,
            MenuInput::Key(MenuKey::Down) => self.step(self.highlight, Direction::Forward),
            MenuInput::Key(MenuKey::Up) => self.step(self.highlight, Direction::Back),
            MenuInput::Key(MenuKey::Home) => self.step(None, Direction::Forward),
            MenuInput::Key(MenuKey::End) => self.step(None, Direction::Back),
        };
        if highlight == self.highlight {
            return MenuOutcome::Unchanged;
        }
        self.highlight = highlight;
        MenuOutcome::Redraw
    }

    fn chosen(&self, index: usize) -> MenuOutcome {
        match self.rows.get(index) {
            Some(Row::Item(row)) if row.item.enabled => MenuOutcome::Chosen(row.item.command),
            _ => MenuOutcome::Unchanged,
        }
    }

    /// The enabled row under the point.
    fn enabled_at(&self, x: i32, y: i32) -> Option<usize> {
        self.rows.iter().position(|row| match row {
            Row::Item(row) => row.item.enabled && row.rect.contains(x, y),
            Row::Separator(_) => false,
        })
    }

    /// The next enabled row from `from` in `direction`, around the end; from `None` the first
    /// (or last) one.
    fn step(&self, from: Option<usize>, direction: Direction) -> Option<usize> {
        let count = self.rows.len();
        let enabled = |index: &usize| matches!(self.rows.get(*index), Some(Row::Item(row)) if row.item.enabled);
        // From `start`, `count` steps go round once and come back to it last.
        let start = from.unwrap_or(match direction {
            Direction::Forward => count.saturating_sub(1),
            Direction::Back => 0,
        });
        let at = |step: usize| match direction {
            Direction::Forward => (start + step) % count,
            Direction::Back => (start + count - step) % count,
        };
        (1..=count).map(at).find(enabled)
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Forward,
    Back,
}

/// Where the menu's top left goes for a click at `anchor` (the bottom-aligned placement of
/// `TrackPopupMenu`): its bottom left at the click, else to the left of it where the right edge
/// would pass the work area, else opening downwards where the top would pass it; then clamped
/// into `work`, the monitor's work area, so it never covers the taskbar.
pub fn place(anchor: (i32, i32), size: (i32, i32), work: Rect) -> (i32, i32) {
    let (x, y) = anchor;
    let (width, height) = size;
    let left = if x + width <= work.right { x } else { x - width };
    let top = if y - height >= work.top { y - height } else { y };
    let left = left.min(work.right - width).max(work.left);
    let top = top.min(work.bottom - height).max(work.top);
    (left, top)
}

/// The parts of `item` in `rect`; `key` is the measured width of its key cap's text.
fn item_row(item: &MenuItem, rect: Rect, key: Option<i32>, scale: f32) -> ItemRow {
    let px = |dip: f32| round(dip * scale);
    let side = px(metrics::ICON);
    let icon_left =
        rect.left + px(metrics::ROW_PADDING + (metrics::ICON_COLUMN - metrics::ICON) / 2.0);
    let icon = rect.centred(icon_left, side, side);
    let mut trail = rect.right - px(metrics::ROW_PADDING);
    let mut trail_left = None;
    let switch = item.switch.map(|on| {
        let track = rect.centred(
            trail - px(metrics::SWITCH_WIDTH),
            px(metrics::SWITCH_WIDTH),
            px(metrics::SWITCH_HEIGHT),
        );
        let (knob, inset) = (px(metrics::KNOB), px(metrics::KNOB_INSET));
        let knob_left = if on { track.right - inset - knob } else { track.left + inset };
        trail_left = Some(track.left);
        trail = track.left - px(metrics::TRAIL_GAP);
        Switch { track, knob: track.centred(knob_left, knob, knob), on }
    });
    let key = key.map(|text| {
        let width = text + px(2.0 * (metrics::KEY_PADDING + metrics::LINE));
        let cap = rect.centred(trail - width, width, px(metrics::KEY_HEIGHT));
        trail_left = Some(cap.left);
        cap
    });
    let text_right = trail_left
        .map_or(rect.right - px(metrics::ROW_PADDING), |left| left - px(metrics::COLUMN_GAP));
    let text_left =
        rect.left + px(metrics::ROW_PADDING + metrics::ICON_COLUMN + metrics::COLUMN_GAP);
    let text = Rect { left: text_left, top: rect.top, right: text_right, bottom: rect.bottom };
    ItemRow { item: item.clone(), rect, icon, text, key, switch }
}

/// The width of a row's trailing parts: the key cap of a text `key` pixels wide and the switch.
fn trail_width(key: Option<i32>, switch: bool, scale: f32) -> i32 {
    let px = |dip: f32| round(dip * scale);
    let key = key.map_or(0, |text| text + px(2.0 * (metrics::KEY_PADDING + metrics::LINE)));
    let switch = if switch { px(metrics::SWITCH_WIDTH) } else { 0 };
    let gap = if key > 0 && switch > 0 { px(metrics::TRAIL_GAP) } else { 0 };
    key + gap + switch
}

/// A line of 1 DIP in whole pixels: 1 up to 199 % scale, 2 from 200 %.
fn line_width(scale: f32) -> i32 {
    round(scale.floor()).max(1)
}

/// `value` rounded to a whole pixel. Every value here is a few thousand pixels at most.
#[expect(clippy::cast_possible_truncation, reason = "menu sizes are far inside i32")]
fn round(value: f32) -> i32 {
    value.round() as i32
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;
