//! What a player runs on: the clock, the sound and the way it wakes the UI.

use std::sync::Arc;

use bsp_model::time::Clock;

use crate::decode::{Sound, Wake};

/// What a player runs on.
pub struct Env {
    pub clock: Arc<dyn Clock>,
    pub sound: Sound,
    /// Wakes the UI when the decode thread has a result.
    pub wake: Wake,
}

impl Env {
    /// The app's environment: results wake `ctx`.
    pub fn new(ctx: &egui::Context, clock: Arc<dyn Clock>, sound: Sound) -> Self {
        let ctx = ctx.clone();
        Self { clock, sound, wake: Arc::new(move || ctx.request_repaint()) }
    }
}
