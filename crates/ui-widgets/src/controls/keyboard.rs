//! A drawing of a keyboard, and of the mouse beside it, whose keys switch on and off: the caps
//! an overlay shows ("Edit layout") and the keys the recorder stores ("Keys to record").
//!
//! - **Keys** stand on a grid of quarter key units, as the caller placed them; the drawing
//!   takes the width it is given and scales with it. A key that is on is filled in the
//!   inverse colour, so it reads without the accent and in both palettes; one that is off is a
//!   field with its edge. A key's label shows where the cap is wide enough for it; its name is
//!   in the tooltip and for screen readers either way.
//! - **Each key is a tab stop** and a toggled button: Space and Enter switch it as a click does.
//! - **The marked key** (the one the caller works on) has a ring in the accent colour.

use bsp_model::clip::overlay::KeyPos;
use egui::accesskit::Role;
use egui::{FontId, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::{self, tokens};

use crate::layout::row;

/// A key's corners and the room between two keys, in points.
const RADIUS: u8 = 3;
const GAP: f32 = 1.0;
/// A label's size as a share of a key's side, and its bounds in points.
const TEXT_SHARE: f32 = 0.4;
const TEXT_SIZES: (f32, f32) = (8.0, 13.0);

/// One key of the drawing.
#[derive(Clone, Copy, Debug)]
pub struct BoardKey<'a> {
    /// Its cell: left, top, width and height in quarter key units.
    pub cell: [u16; 4],
    /// What the cap reads.
    pub label: &'a str,
    /// What the tooltip and screen readers call it.
    pub name: &'a str,
    pub is_on: bool,
    pub is_marked: bool,
}

/// The keys a drawing offers, by position: the keyboard's main block with its function row and the
/// arrow keys, the ones `bsp_input::keys::arrange` knows a place for.
pub fn board_keys() -> impl Iterator<Item = KeyPos> {
    const PLAIN: [(u16, u16); 14] = [
        (0x01, 0x01),
        (0x3B, 0x44),
        (0x57, 0x58),
        (0x29, 0x29),
        (0x02, 0x0E),
        (0x0F, 0x1B),
        (0x2B, 0x2B),
        (0x3A, 0x3A),
        (0x1E, 0x28),
        (0x1C, 0x1C),
        (0x2A, 0x2A),
        (0x2C, 0x36),
        (0x1D, 0x1D),
        (0x38, 0x39),
    ];
    const EXTENDED: [u16; 9] = [0x5B, 0x38, 0x5C, 0x5D, 0x1D, 0x48, 0x4B, 0x50, 0x4D];
    let plain = PLAIN.into_iter().flat_map(|(first, last)| first..=last);
    let plain = plain.map(|code| KeyPos::new(code, false));
    plain.chain(EXTENDED.into_iter().map(|code| KeyPos::new(code, true)))
}

/// The height [`board`] takes at `width` for a grid `grid` quarter units wide and high.
pub fn board_height(width: f32, grid: (u16, u16)) -> f32 {
    width / f32::from(grid.0.max(1)) * f32::from(grid.1)
}

/// The drawing of `keys` on a grid of `grid` quarter units across the available width; the index of
/// the key the user switched this frame. `name` tells two drawings on one page apart.
pub fn board(ui: &mut Ui, keys: &[BoardKey<'_>], grid: (u16, u16), name: &str) -> Option<usize> {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width();
    let quarter = width / f32::from(grid.0.max(1));
    let size = vec2(width, board_height(width, grid));
    let (room, _) = ui.allocate_exact_size(size, Sense::hover());
    let font_size = (quarter * 4.0 * TEXT_SHARE).clamp(TEXT_SIZES.0, TEXT_SIZES.1);
    let font = FontId::new(font_size, fonts::family(TextWeight::Medium));
    let mut switched = None;
    for (index, key) in keys.iter().enumerate() {
        let [x, y, w, h] = key.cell.map(f32::from);
        let min = room.min + vec2(x, y) * quarter;
        let rect = Rect::from_min_size(min, vec2(w, h) * quarter).shrink(GAP);
        let id = ui.make_persistent_id(("board key", name, index));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, response.enabled(), key.is_on, key.name)
        });
        if response.clicked() {
            switched = Some(index);
        }
        if ui.is_rect_visible(rect) {
            let (ground, ink) = if key.is_on {
                (palette.inverse, palette.on_inverse)
            } else {
                (palette.field, palette.text_secondary)
            };
            let fill = row::state_fill(ui, &response, ground);
            let edge = Stroke::new(1.0, palette.line_strong);
            ui.painter().rect(rect, RADIUS, fill, edge, StrokeKind::Inside);
            if key.is_marked {
                let ring = Stroke::new(tokens::RING_WIDTH, palette.accent);
                ui.painter().rect_stroke(rect, RADIUS, ring, StrokeKind::Outside);
            }
            let galley = text::line(ui, key.label, font.clone(), ink, f32::INFINITY);
            if galley.size().x <= rect.width() - 2.0 * GAP {
                let middle = fonts::optical_center(ui.painter(), &font);
                let at = pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - middle);
                ui.painter().galley(at, galley, ink);
            }
            crate::focus::ring_inside(ui, &response, rect, RADIUS);
        }
        response.on_hover_text(key.name);
    }
    switched
}
