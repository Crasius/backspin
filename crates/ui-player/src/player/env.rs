//! What a player runs on: the clock, the sound and the way it wakes the UI.

use std::sync::Arc;
use std::time::Duration;

use bsp_model::time::Clock;

use crate::decode::{Sound, Wake};
use crate::share::OneDecoder;

/// What a player runs on.
pub struct Env {
    pub clock: Arc<dyn Clock>,
    pub sound: Sound,
    /// Has the page drawn when the player has news for it.
    pub wake: Wake,
    /// Has only what follows the playhead drawn anew (`ui_shell::live`).
    pub redraw: Wake,
    /// What it decodes with, by turns with every player that has the same one.
    pub decoder: OneDecoder,
}

impl Env {
    /// The app's environment: results wake `ctx`. The player has a decoder for itself ([`Self::sharing`]).
    pub fn new(ctx: &egui::Context, clock: Arc<dyn Clock>, sound: Sound) -> Self {
        // For a request at once egui draws two frames.
        const ONE_FRAME: Duration = Duration::from_nanos(1);
        let redraw = ui_shell::live::redraws(ctx);
        let ctx = ctx.clone();
        let wake = Arc::new(move || ctx.request_repaint_after(ONE_FRAME));
        Self { clock, sound, wake, redraw, decoder: OneDecoder::default() }
    }

    /// The same with a decoder that other players have too.
    #[must_use]
    pub fn sharing(self, decoder: &OneDecoder) -> Self {
        Self { decoder: decoder.clone(), ..self }
    }
}
