//! What follows the playhead on a page ([`Head`]): the line itself, the tint of what was played, and what lies
//! over the picture. A window draws it anew without the page (`ui_shell::live`) whenever the position or the
//! picture passes another of its marks ([`super::Marks`]).

use std::sync::{Arc, Mutex};

use bsp_model::time::TimeSpan;
use egui::{Painter, Rect, Shape};
use ui_shell::live::Cut;
use ui_theme::theme::look;

use super::core::Core;
use super::lock;

/// The playhead of a player, wherever the player is.
#[derive(Clone)]
pub struct Head(Arc<Mutex<Core>>);

impl Head {
    pub(super) fn of(core: &Arc<Mutex<Core>>) -> Self {
        Self(Arc::clone(core))
    }

    /// Paints in `rect` what `shapes` gives for the position, as long as the page stands. Nothing of it
    /// shows further out than its soft edge.
    pub fn paint(
        &self,
        painter: &Painter,
        rect: Rect,
        shapes: impl Fn(TimeSpan) -> Vec<Shape> + Send + Sync + 'static,
    ) {
        let core = Arc::clone(&self.0);
        let round = look::rounding(painter.ctx());
        ui_shell::live::paint(painter, rect.expand(1.0), move || {
            let at = lock(&core).position();
            let mut shapes = shapes(at);
            round(&mut shapes);
            shapes
        });
    }

    /// Paints over the picture, cut at `rect` and each at its own, what `shapes` gives for the time of the one
    /// on the screen, as long as the page stands.
    pub fn paint_over(
        &self,
        painter: &Painter,
        rect: Rect,
        shapes: impl Fn(TimeSpan) -> Vec<Cut> + Send + Sync + 'static,
    ) {
        let core = Arc::clone(&self.0);
        ui_shell::live::paint_cut(painter, rect, move || {
            let at = {
                let core = lock(&core);
                core.shown().map_or_else(|| core.position(), |shown| shown.at)
            };
            shapes(at)
        });
    }
}
