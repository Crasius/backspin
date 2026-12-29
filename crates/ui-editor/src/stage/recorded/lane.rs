//! The Input lane under the filmstrip: 18 points high across the strip's width and on its time
//! axis, so the playhead runs through both.
//!
//! - **Upper 12 points**: the mouse's speed over the clip as a filled line (the square root of
//!   each step's movement over the clip's most, so slow aiming still shows beside a flick) and
//!   the left clicks as ticks.
//! - **Lower 6 points**: the keyboard's. A short mark where a key goes down; the spans in which the
//!   typing guard held are left empty and hatched, so the user sees that the caps are idle there
//!   because they typed, not because the track is broken.
//! - **The switch** for all layers over the clip sits on the lane's left end, on a patch of the
//!   panel's ground, while a layer can stand over it: it is where the lane starts and does not move
//!   when the layers go off (UL-08). Off, the lane stays, dimmed.
//! - **A track this build cannot read** says why in the lane's place.
//! - **Colours** are the theme's: the lane's ground is the field's, the speed line the secondary
//!   text colour, the ticks the primary one. Nothing here uses the accent but the switch.
//! - **Cost.** The line and the ticks are one mesh, built when the lane's rect, the track or the
//!   colours change and painted as it is after that.

use std::sync::Arc;

use bsp_i18n::t;
use bsp_input::file::Overview;
use egui::accesskit::Role;
use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, Id, Mesh, Pos2, Rect, Sense, Shape, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;
use ui_theme::theme::{self, tokens};
use ui_widgets::controls::{filmstrip, toggles};

use crate::input::State;
use crate::stage::{Stage, choice};

/// A dimmed lane's strength: the layers are off.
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
pub(in crate::stage) struct Drawn {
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

/// The lane in `rect` (module doc); nothing for a clip without recorded input.
pub(in crate::stage) fn show(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let playhead = stage.session.fraction(stage.player.position());
    let is_on = choice::shown(stage.session, stage.layer_defaults).on;
    let has_switch = !stage.layers.over.is_empty();
    let Some(recorded) = stage.session.recorded.as_mut() else { return };
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect_filled(rect, tokens::INPUT_LANE_RADIUS, palette.field);
    let strength = if is_on || !has_switch { 1.0 } else { DIM };
    let inks =
        [palette.text_secondary, palette.text_primary].map(|ink| ink.gamma_multiply(strength));
    let size = tokens::SWITCH_COMPACT;
    let patch = Rect::from_min_size(rect.min, vec2(size.x + tokens::SPACE_S, rect.height()));
    match &recorded.state {
        State::Loading => {}
        State::Ready(overview) => {
            let track = (
                overview.speed.len(),
                overview.clicks.len(),
                overview.auto_counts,
                overview.key_downs.len(),
                overview.guards.len(),
            );
            let place = [rect.left(), rect.top(), rect.width(), rect.height()];
            recorded.lane.build(Key { rect: place.map(f32::to_bits), inks, track }, overview, rect);
            painter.add(Shape::mesh(Arc::clone(&recorded.lane.shape)));
        }
        State::Unreadable(reason) => {
            let left = if has_switch { patch.right() } else { rect.left() } + tokens::SPACE_S;
            unreadable(ui, reason.sentence(), rect.with_min_x(left));
        }
    }
    let x = filmstrip::x_at(rect, playhead);
    let head = Rect::from_min_max(pos2(x - 1.0, rect.top()), pos2(x, rect.bottom()));
    painter.rect_filled(head, 0, palette.inverse);
    if !has_switch {
        return;
    }

    // The switch stands on the panel's ground, where the lane starts.
    ui.painter().rect_filled(patch.expand2(vec2(0.0, 1.0)), 0, palette.panel);
    let place = Rect::from_center_size(pos2(rect.left() + size.x / 2.0, rect.center().y), size);
    let mut turned = is_on;
    let switch = ui_widgets::within(ui, place, |ui| {
        toggles::switch_compact(ui, &mut turned, t!("overlay.switch"))
    });
    if switch.on_hover_text(t!("overlay.switch_key")).changed() {
        choice::change(stage.session, stage.layer_defaults, |layers| layers.on = turned);
    }
}

/// Why the track shows nothing, in one line in `room`; whole on hover.
fn unreadable(ui: &Ui, reason: &str, room: Rect) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let line = text::line(ui, reason, TypeRole::Small.font(), ink, room.width());
    let told = ui.interact(room, Id::unique("input lane unreadable"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, reason));
    if line.elided {
        told.on_hover_text(reason);
    }
    ui.painter().galley(pos2(room.left(), room.center().y - line.size().y / 2.0), line, ink);
}
