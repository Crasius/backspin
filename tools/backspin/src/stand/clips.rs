//! Clips that nobody recorded, for a view without Backspin: each shows a landscape.
//!
//! No film plays. The time that goes by takes a player on (`bsp_view`), so the playhead, the time and all
//! that follows it go as in the app, over a picture that stands. The row of pictures and the sound are
//! here, for the app's own controls to look as they do in it.

use std::collections::HashMap;

use backspin_contract::clip::{ClipId, Span, secs};
use backspin_contract::view::{PlayerNow, Steer};
use egui::{ColorImage, Context, CornerRadius, Id, Rect, TextureHandle, TextureOptions, Ui};
use ui_theme::theme::tokens;
use ui_view::{Film, Level, Players, Playhead, Strip, Whose};

use super::colors;

/// One of them is a clip's: the pictures of the example add-on with every building block.
static LANDSCAPES: [&[u8]; 2] = [
    include_bytes!("../../../../addons/examples/gallery/pictures/dawn.png"),
    include_bytes!("../../../../addons/examples/gallery/pictures/dusk.png"),
];
/// So long the view goes over a landscape from one side to the other, and then back.
const WAY: i64 = 30_000;
/// The time from one picture of a row to the next.
const STEP: Span = secs(3);

/// What `clip` shows at a time: a part of its landscape, another one than a moment before.
pub(super) fn landscape(clip: ClipId, at: Span) -> Option<ColorImage> {
    let file = LANDSCAPES[usize::from(clip.0.is_multiple_of(2))];
    let whole = image::load_from_memory(file).ok()?.to_rgba8();
    let (width, height) = (whole.width() / 8 * 7, whole.height() / 8 * 7);
    let gone = at.millis().rem_euclid(2 * WAY);
    let left = i64::from(whole.width() - width) * gone.min(2 * WAY - gone) / WAY;
    let part = image::imageops::crop_imm(&whole, u32::try_from(left).ok()?, 0, width, height);
    colors(&part.to_image())
}

/// The players of a view, without a clip.
pub(super) struct Clips {
    ctx: Option<Context>,
    /// The rows of pictures somebody asked for.
    rows: HashMap<ClipId, Vec<TextureHandle>>,
    level: Level,
}

impl Default for Clips {
    fn default() -> Self {
        let level = Level { volume: 0.8, is_muted: false };
        Self { ctx: None, rows: HashMap::new(), level }
    }
}

impl Clips {
    pub fn begin_frame(&mut self, ctx: &Context) {
        self.ctx = Some(ctx.clone());
    }
}

impl Players for Clips {
    fn now(&mut self, _: Whose<'_>) -> Option<PlayerNow> {
        None
    }

    fn watches(&mut self, _: Whose<'_>, _: Vec<f64>) {}

    fn steer(&mut self, _: Whose<'_>, _: Steer) {}

    fn film(&mut self, _: &mut Ui, _: Whose<'_>, _: Rect, _: CornerRadius) -> Film {
        Film::Still(None)
    }

    fn waits(&self, _: Whose<'_>) -> Option<String> {
        None
    }

    fn fault(&self, _: Whose<'_>) -> Option<String> {
        None
    }

    fn strip(&mut self, clip: ClipId) -> Strip {
        let Some(ctx) = &self.ctx else { return Strip::default() };
        let row = self.rows.entry(clip).or_insert_with(|| {
            let times = (0..).map(|cell| Span(cell * STEP.millis()));
            let pictures =
                times.take(tokens::FILMSTRIP_FRAMES).filter_map(|at| landscape(clip, at));
            pictures.map(|own| ctx.load_texture("row", own, TextureOptions::LINEAR)).collect()
        });
        Strip { cells: row.iter().map(|own| Some(own.id())).collect(), aspect: 16.0 / 9.0 }
    }

    fn playhead(&mut self, _: Whose<'_>, _: f32) -> Option<Playhead> {
        None
    }

    fn level(&self) -> Level {
        self.level
    }

    fn set_level(&mut self, level: Level) {
        self.level = level;
    }

    fn drawn(&mut self, _: Id) {}
}
