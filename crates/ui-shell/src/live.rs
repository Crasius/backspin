//! Parts of a page that move while the rest of it stands still ([`paint`]): the playhead of a clip that
//! plays. Whoever moves them has the window draw its last frame once more ([`redraws`]), with these parts
//! as they are then and everything else as it was. The page has no pass for it, which would cost several
//! times as much.
//!
//! - **A part is asked for its shapes** for every frame that is drawn, on the window's thread. It may take a
//!   lock that is held for microseconds and wait for nothing else.
//! - **It stands at its place** in the page's order: what the page paints later lies above it.
//! - **Only where its shapes are or were is drawn anew**, with everything of the page that reaches into it,
//!   once each of the window's buffers holds the page (`crate::window`, screen). Several parts share one
//!   area, the smallest around all of them.
//! - **Text only as a galley the page's pass laid out.** egui makes a letter's picture in the pass that
//!   first shows it.
//! - **Without a window** (a test) a redraw is a pass of the page.
//! - A window keeps its last frame for this only while a part is on it (a few hundred KB).

use std::sync::Arc;
use std::time::Duration;

use egui::emath::TSTransform;
use egui::epaint::{ClippedPrimitive, ClippedShape, shape_transform};
use egui::{Color32, Context, Id, PaintCallback, Painter, Rect, Shape};

/// Such a part, as the painter finds it among what egui made of the page.
pub(crate) struct Live {
    ctx: Context,
    opacity: f32,
    shapes: Box<dyn Fn() -> Vec<Cut> + Send + Sync>,
}

/// A shape and the rectangle it is cut at.
pub type Cut = (Rect, Shape);

/// Paints what `shapes` gives, anew with every frame. It is cut at `rect`, and a redraw touches nothing
/// outside, nor what the shapes do not reach.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    shapes: impl Fn() -> Vec<Shape> + Send + Sync + 'static,
) {
    let whole = |shape| (Rect::EVERYTHING, shape);
    paint_cut(painter, rect, move || shapes().into_iter().map(whole).collect());
}

/// [`paint`] for shapes that are also cut each by itself.
pub fn paint_cut(
    painter: &Painter,
    rect: Rect,
    shapes: impl Fn() -> Vec<Cut> + Send + Sync + 'static,
) {
    let (ctx, opacity) = (painter.ctx().clone(), painter.opacity());
    let live = Live { ctx, opacity, shapes: Box::new(shapes) };
    painter.add(PaintCallback { rect, callback: Arc::new(live) });
}

impl Live {
    /// The part as it is now, cut at `clip_rect`.
    pub(crate) fn drawn(&self, clip_rect: Rect, pixels_per_point: f32) -> Vec<ClippedPrimitive> {
        self.ctx.tessellate(self.shapes(clip_rect), pixels_per_point)
    }

    /// Its shapes as they are now.
    pub(crate) fn shapes(&self, clip_rect: Rect) -> Vec<ClippedShape> {
        let opacity = self.opacity;
        let clipped = |(own, mut shape): Cut| {
            if opacity < 1.0 {
                shape_transform::adjust_colors(&mut shape, move |color| {
                    // Letters laid out without a colour take the galley's own later.
                    if *color != Color32::PLACEHOLDER {
                        *color = color.gamma_multiply(opacity);
                    }
                });
            }
            let clip_rect = own.intersect(clip_rect);
            ClippedShape { clip_rect, shape, transform_after_tessellation: TSTransform::IDENTITY }
        };
        (self.shapes)().into_iter().map(clipped).collect()
    }
}

/// Has a window draw its last frame once more.
#[derive(Clone)]
pub(crate) struct Again(pub(crate) Arc<dyn Fn() + Send + Sync>);

/// What has the window of `ctx` draw its moving parts anew, from any thread (module doc).
pub fn redraws(ctx: &Context) -> Arc<dyn Fn() + Send + Sync> {
    // For a request at once egui draws two frames.
    const ONE_FRAME: Duration = Duration::from_nanos(1);
    if let Some(Again(window)) = ctx.data(|data| data.get_temp(Id::NULL)) {
        return window;
    }
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint_after(ONE_FRAME))
}
