//! What stands on the picture of the full-screen player: its buttons, cards and popups, its
//! feedback pill and play flash, its scrims and its rest line. They stand on the clip, whatever the
//! theme, so they draw in the dark palette ([`PALETTE`]) in both themes, as the filmstrip's markers
//! do; white and black at an alpha are `rgba(255,255,255,a)` and `rgba(0,0,0,a)`. The chrome fades
//! as one through its `Ui`'s opacity, so none of them takes a fade of its own.
//!
//! - [`button`]: icon buttons, the play disc, text buttons and the speeds.
//! - [`card`]: the cards popups, previews and the keys sheet stand on, their heads, menu items
//!   and key caps.
//! - [`pill`]: the feedback pill, the play flash and the rest line.
//! - [`scrim`] behind the title row and the dock, [`vignette`] at the ambient fill's edge,
//!   [`separator`] between groups of buttons.

pub mod button;
pub mod card;
pub mod pill;

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Painter, Rect, Response, Sense, Ui, pos2, vec2};
use ui_theme::theme::tokens::full;
use ui_theme::theme::{self, Palette};

/// The palette of everything on the picture (module doc).
pub const PALETTE: Palette = theme::DARK;

/// White at `alpha` (0 to 1).
pub fn white(alpha: f32) -> Color32 {
    Color32::WHITE.gamma_multiply(alpha)
}

/// Black at `alpha` (0 to 1).
pub fn black(alpha: f32) -> Color32 {
    Color32::BLACK.gamma_multiply(alpha)
}

/// Which edge a scrim darkens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Behind the title row (`.scrim-t`: black 72 % at the top, 36 % at 48 %, none at the foot).
    Top,
    /// Behind the dock (`.scrim-b`: black 86 % at the foot, 52 % at 48 %, none at the top).
    Bottom,
}

/// A scrim over `rect`, as one mesh of two bands; the painter's opacity fades it with the chrome.
pub fn scrim(painter: &Painter, rect: Rect, edge: Edge) {
    let (near, middle) = match edge {
        Edge::Top => (0.72, 0.36),
        Edge::Bottom => (0.86, 0.52),
    };
    let stops = match edge {
        Edge::Top => [(0.0, near), (0.48, middle), (1.0, 0.0)],
        Edge::Bottom => [(0.0, 0.0), (0.52, middle), (1.0, near)],
    };
    let mut mesh = Mesh::default();
    for (at, alpha) in stops {
        let y = rect.top() + rect.height() * at;
        let color = black(alpha);
        mesh.vertices.push(Vertex { pos: pos2(rect.left(), y), uv: WHITE_UV, color });
        mesh.vertices.push(Vertex { pos: pos2(rect.right(), y), uv: WHITE_UV, color });
    }
    for band in 0..2_u32 {
        let top = band * 2;
        mesh.add_triangle(top, top + 1, top + 2);
        mesh.add_triangle(top + 1, top + 3, top + 2);
    }
    painter.add(mesh);
}

/// The ambient fill's darker edge over `rect` (`.amb-edge`: an ellipse through the corners, clear
/// to 55 % of its reach, black at 55 % at its rim), as one mesh of a ring.
pub fn vignette(painter: &Painter, rect: Rect) {
    const SEGMENTS: u32 = 48;
    const CLEAR: f32 = 0.55;
    let center = rect.center();
    let reach = rect.size() / 2.0 * std::f32::consts::SQRT_2;
    let mut mesh = Mesh::default();
    for segment in 0..SEGMENTS {
        let turn = std::f32::consts::TAU * f32::from(u16::try_from(segment).unwrap_or(0))
            / f32::from(u16::try_from(SEGMENTS).unwrap_or(1));
        let toward = vec2(turn.cos() * reach.x, turn.sin() * reach.y);
        mesh.vertices.push(Vertex {
            pos: center + toward * CLEAR,
            uv: WHITE_UV,
            color: Color32::TRANSPARENT,
        });
        mesh.vertices.push(Vertex { pos: center + toward, uv: WHITE_UV, color: black(0.55) });
    }
    for segment in 0..SEGMENTS {
        let (inner, outer) = (2 * segment, 2 * segment + 1);
        let (next_inner, next_outer) =
            (2 * ((segment + 1) % SEGMENTS), 2 * ((segment + 1) % SEGMENTS) + 1);
        mesh.add_triangle(inner, outer, next_outer);
        mesh.add_triangle(inner, next_outer, next_inner);
    }
    painter.add(mesh);
}

/// A separator between groups of buttons (`.sep`: 1 by 24 in white at 16 %, 4 at either side).
pub fn separator(ui: &mut Ui) -> Response {
    let size = vec2(full::SEPARATOR.x + 2.0 * full::SEPARATOR_MARGIN, full::BUTTON);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let line = Rect::from_center_size(rect.center(), full::SEPARATOR);
    ui.painter().rect_filled(line, 0, white(0.16));
    response
}
