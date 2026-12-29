//! What stands over the drawn pieces while the user arranges them (`super`): their edges, the
//! rings, the handles and the tag, and the pointer's shape.

use backspin_contract::layer::UNIT;
use egui::{Color32, CursorIcon, FontId, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::tokens;
use ui_widgets::picture::{PALETTE as PICTURE, black, white};

use super::{Drawn, GAP, Grid, Landing, Of, PieceGrip};
use crate::{Ctx, Target};

/// The not-recorded dot: its radius and its distance from the piece's top right corner, in points.
const DOT: f32 = 2.0;
const DOT_INSET: f32 = 4.5;
/// A piece's corners, in points.
const RADIUS: u8 = 3;
/// A label's size as a share of a unit, and its bounds in points.
const TEXT_SHARE: f32 = 0.36;
const TEXT_SIZES: (f32, f32) = (8.0, 16.0);
/// A handle as drawn: its length as a share of the piece's side and its thickness in points.
const HANDLE_SHARE: f32 = 0.5;
const HANDLE: f32 = 4.0;

/// Over the drawn layer: each shown piece's faint edge, the one under the pointer lighter, the
/// not-recorded dot, the picked one's ring, handles and tag, and the dragged one at its landing.
pub(super) fn paint<T: Target>(
    ui: &Ui,
    ctx: &mut Ctx<'_, T>,
    (of, grid, picture): (Of<'_>, Grid, Rect),
    drawn: &[Drawn],
    landing: Option<Landing>,
) {
    let accent = theme::palette(ui.ctx()).accent;
    let font_size = (grid.quarter * f32::from(UNIT) * TEXT_SHARE).clamp(TEXT_SIZES.0, TEXT_SIZES.1);
    let font = FontId::new(font_size, fonts::family(TextWeight::Medium));
    let middle = fonts::optical_center(ui.painter(), &font);
    let shows = of.shows(ctx);
    let painter = ui.painter();
    for (key, cell, is_recorded, response) in drawn {
        let is_dragged = landing.is_some_and(|landing| landing.0 == *key);
        let rect = grid.rect(*cell).shrink(GAP);
        painter.rect_stroke(rect, RADIUS, Stroke::new(1.0, white(0.35)), StrokeKind::Inside);
        if response.hovered() && !is_dragged {
            painter.rect_filled(rect, RADIUS, white(0.12));
        }
        if !is_recorded {
            let at = pos2(rect.right() - DOT_INSET, rect.top() + DOT_INSET);
            painter.circle_filled(at, DOT, white(0.9));
        }
        if ctx.edit.picked == Some(*key) && !is_dragged {
            let ring = Stroke::new(tokens::RING_WIDTH, accent);
            painter.rect_stroke(rect, RADIUS, ring, StrokeKind::Outside);
        }
        ui_widgets::focus::ring_inside(ui, response, rect, RADIUS);
    }
    let Some(board) = ctx.edit.texts.made_mut(of.layer.part) else { return };
    if let Some((key, cell, _, fits)) = landing {
        let rect = grid.rect(cell).shrink(GAP);
        let (stroke, fill, ink) = if fits {
            (accent, PICTURE.inverse, PICTURE.on_inverse)
        } else {
            (PICTURE.danger, PICTURE.danger, PICTURE.on_danger)
        };
        let ring = Stroke::new(tokens::RING_WIDTH, stroke);
        ui.painter().rect(rect, RADIUS, fill, ring, StrokeKind::Outside);
        words(ui, rect, board.reads(shows.shown(), key), (&font, middle), ink);
    }
    let held = landing.map(|landing| (landing.0, landing.1));
    for key in [ctx.edit.hovered, ctx.edit.picked].into_iter().flatten() {
        let cell = match held {
            Some((dragged, cell)) if dragged == key => cell,
            _ => match drawn.iter().find(|own| own.0 == key) {
                Some(own) => own.1,
                None => continue,
            },
        };
        knobs(ui, grid.rect(cell).shrink(GAP));
    }
    if let Some(key) = ctx.edit.picked
        && let Some(cell) = held
            .filter(|(dragged, _)| *dragged == key)
            .map(|(_, cell)| cell)
            .or_else(|| drawn.iter().find(|own| own.0 == key).map(|own| own.1))
    {
        let words = board.tag_of(key, cell);
        crate::canvas::tag(ui, grid.rect(cell).shrink(GAP), words, picture);
    }
}

/// `label` centred in `rect` in `font`, smaller where the piece is narrow, when it fits.
fn words(ui: &Ui, rect: Rect, label: &str, (font, middle): (&FontId, f32), ink: Color32) {
    if label.is_empty() {
        return;
    }
    let room = rect.width() - 4.0 * GAP;
    let mut font = font.clone();
    let mut galley = text::line(ui, label, font.clone(), ink, f32::INFINITY);
    let mut middle = middle;
    if galley.size().x > room && room > 0.0 {
        // A word too long for its piece is set smaller, down to the least size.
        let size = (font.size * room / galley.size().x).max(TEXT_SIZES.0);
        middle *= size / font.size;
        font.size = size;
        galley = text::line(ui, label, font, ink, f32::INFINITY);
    }
    if galley.size().x <= rect.width() {
        let at = pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - middle);
        ui.painter().galley(at, galley, ink);
    }
}

/// The two handles of the piece at `rect`, as bars on its right and bottom edge.
fn knobs(ui: &Ui, rect: Rect) {
    let (light, dark) = (white(0.95), black(0.55));
    let right = Rect::from_center_size(
        pos2(rect.right(), rect.center().y),
        vec2(HANDLE, rect.height() * HANDLE_SHARE),
    );
    let bottom = Rect::from_center_size(
        pos2(rect.center().x, rect.bottom()),
        vec2(rect.width().min(rect.height() * 2.0) * HANDLE_SHARE, HANDLE),
    );
    for bar in [right, bottom] {
        ui.painter().rect(bar, 2, light, Stroke::new(1.0, dark), StrokeKind::Outside);
    }
}

/// The pointer's shape: the hand over a piece, the arrows over a handle and while sizing.
pub(super) fn cursor(ui: &Ui, grip: Option<PieceGrip>, over_piece: bool) {
    let icon = match grip {
        Some(PieceGrip::Move(_)) => CursorIcon::Grabbing,
        Some(PieceGrip::Width(_)) => CursorIcon::ResizeHorizontal,
        Some(PieceGrip::Height(_)) => CursorIcon::ResizeVertical,
        None if over_piece => CursorIcon::Grab,
        None => return,
    };
    ui.ctx().set_cursor_icon(icon);
}
