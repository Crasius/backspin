//! What one frame painted, as the layout checks read it: every layer's text shapes with their clip
//! rects, the filled rects of popups and tooltips, and egui's `show_expand_width` debug marks.
//! Captured at the end of the pass while [`frame`] asks for it.

use std::sync::Arc;

use egui::epaint::{Shape, TextShape};
use egui::{Color32, Context, Id, LayerId, Order, Rect, Ui};
use egui_kittest::Harness;

use crate::surfaces;

/// Overlaps smaller than this on either axis are glyph extents touching.
pub const OVERLAP: f32 = 2.0;
/// egui's `show_expand_width` marks: a light blue outline around the widget and red lines.
const EXPAND_OUTLINE: Color32 = Color32::LIGHT_BLUE;
const EXPAND_LINE: Color32 = Color32::from_rgb(200, 0, 0);

fn capture_id() -> Id {
    Id::unique("ui-theme clip check capture")
}

fn captured_id() -> Id {
    Id::unique("ui-theme clip check captured")
}

/// One text as painted: where its glyphs are, what clips it, and on which layer.
#[derive(Clone)]
pub struct PaintedText {
    pub layer: LayerId,
    pub text: String,
    pub ink: Rect,
    /// The glyphs of each row: a text wrapped in a row of widgets starts its first row where the
    /// widget before it ends, so `ink` covers more than the glyphs do.
    pub rows: Vec<Rect>,
    pub clip: Rect,
    pub is_elided: bool,
}

impl PaintedText {
    pub fn visible(&self) -> Rect {
        self.ink.intersect(self.clip)
    }

    /// Whether the visible glyphs of a row of `self` and a row of `other` overlap.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.rows.iter().any(|mine| {
            other.rows.iter().any(|theirs| {
                let overlap = mine.intersect(self.clip).intersect(theirs.intersect(other.clip));
                overlap.width() > OVERLAP && overlap.height() > OVERLAP
            })
        })
    }
}

#[derive(Clone)]
pub struct Captured {
    pub texts: Vec<PaintedText>,
    /// Filled rects on layers above the panels (popup and tooltip frames): layer, rect and clip.
    pub popups: Vec<(LayerId, Rect, Rect)>,
    /// The icons (`crate::theme::icons::paint`), each with its layer and clip.
    pub icons: Vec<(LayerId, Rect, Rect)>,
    /// Every other rect that shows, a frame or a fill: layer, rect and clip.
    pub boxes: Vec<(LayerId, Rect, Rect)>,
    /// Widgets that asked for more width than their parent had left: the widget's rect and clip.
    pub widening: Vec<(Rect, Rect)>,
    /// Where the room of a widening widget ended: x and the widget's vertical span.
    pub room_ends: Vec<(f32, egui::Rangef)>,
    /// Regions that clip on purpose ([`surfaces::mark_clipping`], [`surfaces::mark_self_zoom`]).
    pub exempt: Vec<Rect>,
    pub screen: Rect,
}

impl Default for Captured {
    fn default() -> Self {
        Self {
            texts: Vec::new(),
            popups: Vec::new(),
            icons: Vec::new(),
            boxes: Vec::new(),
            widening: Vec::new(),
            room_ends: Vec::new(),
            exempt: Vec::new(),
            screen: Rect::NOTHING,
        }
    }
}

/// Captures the shapes of every layer at the end of each pass while [`frame`] asks for them.
pub fn install(ctx: &Context) {
    ctx.on_end_pass("ui-theme clip check", Arc::new(capture));
}

pub fn is_popup(layer: LayerId) -> bool {
    matches!(layer.order, Order::Foreground | Order::Tooltip)
}

/// Paints one frame with egui's widening marks and returns it as the checks see it, then one
/// frame without the marks.
///
/// egui has the marks only with debug assertions (`Style::debug` and the marks in
/// `Ui::allocate_space` are `cfg(debug_assertions)`), and nothing else tells a widget that asked
/// for more room. A release test run (`cargo test --release`) therefore checks everything but the
/// widening widgets; the debug runs, which the gate uses, check those too.
pub fn frame<S>(harness: &mut Harness<'_, S>) -> Captured {
    harness.ctx.data_mut(|data| data.insert_temp(capture_id(), true));
    show_widening(harness, true);
    harness.step();
    show_widening(harness, false);
    let captured = harness.ctx.data_mut(|data| {
        data.insert_temp(capture_id(), false);
        data.remove_temp::<Captured>(captured_id()).unwrap_or_default()
    });
    harness.step();
    captured
}

/// Turns egui's widening marks on or off ([`frame`]).
#[cfg(debug_assertions)]
fn show_widening<S>(harness: &Harness<'_, S>, is_on: bool) {
    harness.ctx.all_styles_mut(|style| style.debug.show_expand_width = is_on);
}

/// Without debug assertions egui has no widening marks to show ([`frame`]).
#[cfg(not(debug_assertions))]
const fn show_widening<S>(_harness: &Harness<'_, S>, _is_on: bool) {}

fn capture(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    if !ctx.data(|data| data.get_temp::<bool>(capture_id()).unwrap_or(false)) {
        return;
    }
    let mut layers: Vec<LayerId> = ctx.memory(|memory| memory.layer_ids().collect());
    if !layers.contains(&LayerId::background()) {
        layers.insert(0, LayerId::background());
    }
    let mut captured = Captured {
        exempt: surfaces::clipping_regions(&ctx),
        screen: ctx.content_rect(),
        ..Captured::default()
    };
    for layer in layers {
        let transform = ctx.layer_transform_to_global(layer);
        ctx.graphics(|graphics| {
            let Some(list) = graphics.get(layer) else { return };
            for clipped in list.all_entries() {
                if let Some(transform) = transform {
                    let mut moved = clipped.clone();
                    moved.transform(transform);
                    collect(layer, moved.clip_rect, &moved.shape, &mut captured);
                } else {
                    collect(layer, clipped.clip_rect, &clipped.shape, &mut captured);
                }
            }
        });
    }
    ctx.data_mut(|data| data.insert_temp(captured_id(), captured));
}

#[expect(
    clippy::float_cmp,
    reason = "egui's debug lines are vertical when both ends share the x it painted them at"
)]
fn collect(layer: LayerId, clip: Rect, shape: &Shape, captured: &mut Captured) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(layer, clip, shape, captured)),
        Shape::Text(text) => {
            if let Some(painted) = painted_text(layer, clip, text) {
                captured.texts.push(painted);
            }
        }
        Shape::Rect(rect)
            if rect.stroke.color == EXPAND_OUTLINE && rect.fill == Color32::TRANSPARENT =>
        {
            captured.widening.push((rect.rect, clip));
        }
        Shape::Rect(rect) if rect.brush.is_some() => {
            captured.icons.push((layer, rect.rect, clip));
        }
        Shape::Rect(rect) if rect.blur_width == 0.0 => {
            if is_popup(layer) && rect.fill.a() > 0 {
                captured.popups.push((layer, rect.rect, clip));
            }
            if rect.fill.a() > 0 || !rect.stroke.is_empty() {
                captured.boxes.push((layer, rect.rect, clip));
            }
        }
        Shape::LineSegment { points: [a, b], stroke }
            if stroke.color == EXPAND_LINE && a.x == b.x =>
        {
            captured.room_ends.push((a.x, egui::Rangef::new(a.y.min(b.y), a.y.max(b.y))));
        }
        _ => {}
    }
}

fn painted_text(layer: LayerId, clip: Rect, shape: &TextShape) -> Option<PaintedText> {
    let text = shape.galley.text().trim();
    if text.is_empty() || shape.angle != 0.0 || shape.opacity_factor <= 0.0 {
        return None;
    }
    let offset = shape.pos.to_vec2();
    let ink = shape.galley.mesh_bounds.translate(offset);
    let rows = shape
        .galley
        .rows
        .iter()
        .map(|row| row.visuals.mesh_bounds.translate(offset + row.pos.to_vec2()))
        .filter(Rect::is_positive)
        .collect();
    ink.is_positive().then(|| PaintedText {
        layer,
        text: text.to_owned(),
        ink,
        rows,
        clip,
        is_elided: shape.galley.elided,
    })
}

#[cfg(test)]
mod tests {
    use egui::{Rect, Sense, UiBuilder, pos2, vec2};
    use egui_kittest::Harness;

    use super::frame;

    #[test]
    fn a_widget_wider_than_its_room_is_marked_where_egui_can_mark_it() {
        let mut harness = Harness::builder()
            .with_size(vec2(300.0, 100.0))
            .with_context_setup(crate::test_support::install)
            .build_ui(|ui| {
                let room = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 40.0));
                let mut child = ui.new_child(UiBuilder::new().max_rect(room));
                child.set_clip_rect(room);
                child.allocate_exact_size(vec2(160.0, 20.0), Sense::hover());
            });
        harness.run();
        let captured = frame(&mut harness);
        // Release builds have no marks (frame's doc); the rest of the frame is still captured.
        assert_eq!(
            !captured.widening.is_empty(),
            cfg!(debug_assertions),
            "{:?}",
            captured.widening
        );
        assert!(captured.screen.is_positive(), "the frame was captured");
    }
}
