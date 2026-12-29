//! The Input lane under the filmstrip: 18 points high across the strip's width and on its time
//! axis, so the playhead runs through both.
//!
//! - **Upper 12 points**: the mouse's speed over the clip as a filled line (the square root of
//!   each step's movement over the clip's most, so slow aiming still shows beside a flick) and
//!   the left clicks as ticks.
//! - **Lower 6 points**: the keyboard's. A short mark where a key goes down; the spans in which the
//!   typing guard held are left empty and hatched, so the user sees that the caps are idle there
//!   because they typed, not because the track is broken.
//! - **The switch** of the layer sits on the lane's left end, on a patch of the panel's ground:
//!   it is where the lane starts and does not move when the layer goes off (UL-08). Off, the lane
//!   stays, dimmed.
//! - **Colours** are the theme's: the lane's ground is the field's, the speed line the secondary
//!   text colour, the ticks the primary one. Nothing here uses the accent but the switch.
//! - **Cost.** The line and the ticks are one mesh, built when the lane's rect, the track or the
//!   colours change and painted as it is after that.

use std::sync::Arc;

use bsp_i18n::t;
use bsp_input::file::Overview;
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, Mesh, Pos2, Rect, Shape, Ui, pos2, vec2};
use ui_theme::theme::{self, tokens};
use ui_widgets::controls::{filmstrip, toggles};

use crate::stage::{Stage, choice};

/// A dimmed lane's strength: the layer is off.
const DIM: f32 = 0.45;
/// The least height a step with movement shows, and a click's tick's width, in points.
const LEAST: f32 = 1.0;
const TICK: f32 = 1.0;
/// The room from one stroke of a guard span's hatching to the next, in points.
const HATCH: f32 = 4.0;

/// What the lane's mesh was built from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    rect: [u32; 4],
    inks: [Color32; 2],
    /// The track's steps, clicks, key presses and guard spans: another clip's differ.
    track: (usize, usize, u32, usize, usize),
}

/// The lane as drawn.
#[derive(Default)]
pub(crate) struct Drawn {
    shape: Arc<Mesh>,
    key: Option<Key>,
    /// The strokes of the guard spans' hatching in the mesh, for the walkthroughs.
    pub hatches: usize,
}

impl Drawn {
    fn build(&mut self, key: Key, overview: &Overview, rect: Rect) {
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.hatches = 0;
        let shape = Arc::make_mut(&mut self.shape);
        shape.clear();
        let base = rect.top() + tokens::INPUT_LANE_SPEED;
        let most = overview.speed.iter().copied().max().unwrap_or(0).max(1);
        let steps = overview.speed.len().max(1);
        let step = rect.width() / count(steps);
        for (index, moved) in overview.speed.iter().enumerate() {
            if *moved == 0 {
                continue;
            }
            let level = ui_theme::narrow((f64::from(*moved) / f64::from(most)).sqrt());
            let height = (level * (tokens::INPUT_LANE_SPEED - 1.0)).max(LEAST);
            let left = rect.left() + step * count(index);
            let bar = Rect::from_min_max(pos2(left, base - height), pos2(left + step, base));
            quad(shape, bar, key.inks[0]);
        }
        let (from, to) = overview.span_ms;
        let length = f64::from(to.saturating_sub(from).max(1));
        let x_of = |at_ms: u32| {
            let at = ui_theme::narrow(f64::from(at_ms.saturating_sub(from)) / length);
            filmstrip::x_at(rect, at.clamp(0.0, 1.0))
        };
        for click in &overview.clicks {
            let x = x_of(*click);
            let tick = Rect::from_min_max(pos2(x, rect.top() + 1.0), pos2(x + TICK, base));
            quad(shape, tick, key.inks[1]);
        }
        let (top, bottom) = (base + 1.0, rect.bottom() - 1.0);
        for down in &overview.key_downs {
            let x = x_of(*down);
            quad(shape, Rect::from_min_max(pos2(x, top), pos2(x + TICK, bottom)), key.inks[0]);
        }
        for (start, end) in &overview.guards {
            let (left, right) = (x_of(*start), x_of(*end).max(x_of(*start) + HATCH));
            let lean = bottom - top;
            let mut x = left;
            while x + lean <= right {
                slash(shape, (pos2(x, bottom), pos2(x + lean, top)), key.inks[0]);
                self.hatches += 1;
                x += HATCH;
            }
        }
    }
}

/// `value` as a float; a lane has a few hundred steps.
fn count(value: usize) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

/// One stroke of a guard span's hatching, [`TICK`] wide, from `foot` up to `head`.
fn slash(mesh: &mut Mesh, (foot, head): (Pos2, Pos2), color: Color32) {
    let first = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
    let wide = vec2(TICK, 0.0);
    let corners = [head, head + wide, foot + wide, foot];
    mesh.vertices.extend(corners.map(|pos| Vertex { pos, uv: WHITE_UV, color }));
    mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
}

fn quad(mesh: &mut Mesh, rect: Rect, color: Color32) {
    let first = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    mesh.vertices.extend(corners.map(|pos| Vertex { pos, uv: WHITE_UV, color }));
    mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
}

/// The lane in `rect` (module doc).
pub(crate) fn show(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let Some(look) = super::look(stage.session, stage.overlay_defaults) else { return };
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let is_over = !stage.layers.over.is_empty();
    let is_shown =
        if is_over { choice::shown(stage.session, stage.layer_defaults).on } else { look.is_on };
    let palette = theme::palette(ui.ctx());
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect_filled(rect, tokens::INPUT_LANE_RADIUS, palette.field);
    let strength = if is_shown { 1.0 } else { DIM };
    let inks =
        [palette.text_secondary, palette.text_primary].map(|ink| ink.gamma_multiply(strength));
    let playhead = stage.session.fraction(stage.player.position());
    if let Some(overlay) = stage.session.overlay.as_mut()
        && let Some(ready) = overlay.layer.ready()
    {
        let overview = &ready.overview;
        let track = (
            overview.speed.len(),
            overview.clicks.len(),
            overview.auto_counts,
            overview.key_downs.len(),
            overview.guards.len(),
        );
        let key = Key {
            rect: [rect.left(), rect.top(), rect.width(), rect.height()].map(f32::to_bits),
            inks,
            track,
        };
        overlay.lane.build(key, overview, rect);
        painter.add(Shape::mesh(Arc::clone(&overlay.lane.shape)));
    }
    let x = filmstrip::x_at(rect, playhead);
    let head = Rect::from_min_max(pos2(x - 1.0, rect.top()), pos2(x, rect.bottom()));
    painter.rect_filled(head, 0, palette.inverse);

    // The switch stands on the panel's ground, where the lane starts.
    let size = tokens::SWITCH_COMPACT;
    let patch = Rect::from_min_size(rect.min, vec2(size.x + tokens::SPACE_S, rect.height()));
    ui.painter().rect_filled(patch.expand2(vec2(0.0, 1.0)), 0, palette.panel);
    let place = Rect::from_center_size(pos2(rect.left() + size.x / 2.0, rect.center().y), size);
    let mut is_on = is_shown;
    let switch = ui_widgets::within(ui, place, |ui| {
        toggles::switch_compact(ui, &mut is_on, t!("overlay.switch"))
    });
    if switch.on_hover_text(t!("overlay.switch_key")).changed() {
        if is_over {
            choice::change(stage.session, stage.layer_defaults, |layers| layers.on = is_on);
        } else {
            super::change(stage, |overlay| overlay.on = is_on);
        }
    }
}
