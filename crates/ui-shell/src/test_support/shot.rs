//! A harness's frame as a picture, drawn by the window's own painter ([`shot`]).
//!
//! egui hands a painter only what changed of its pictures (the font atlas, the icons), once, and the
//! harness's own renderer takes it. So [`keep_pictures`] keeps a copy from the first frame on, for a
//! harness that is asked for a picture later; it goes with the harness.

use egui::{Context, FullOutput, TextureId, TexturesDelta};
use egui_kittest::Harness;

use crate::canvas::Canvas;
use crate::over::Call;
use crate::platform::Card;
use crate::platform::offscreen::Offscreen;

/// A frame as rows of pixels from the top, four bytes each, red first, with premultiplied alpha.
pub struct Shot {
    pub size: [u32; 2],
    pub pixels: Vec<u8>,
}

/// What a painter would hold by now.
#[derive(Default)]
struct Kept {
    pictures: TexturesDelta,
    /// Freed with the last frame, which may still show them.
    freed: Vec<TextureId>,
}

impl egui::Plugin for Kept {
    fn debug_name(&self) -> &'static str {
        "the pictures of a shot"
    }

    fn output_hook(&mut self, _ctx: &Context, output: &mut FullOutput) {
        for id in self.freed.drain(..) {
            self.pictures.set.remove(&id);
        }
        let mut new = output.textures_delta.clone();
        self.freed.extend(new.free.drain());
        self.pictures.append(new);
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        // No painter takes them, and egui complains of a delta nobody took.
        self.pictures.clear();
    }
}

/// Keeps what [`shot`] draws `ctx`'s frames with; called before its first pass.
pub fn keep_pictures(ctx: &Context) {
    ctx.add_plugin(Kept::default());
}

/// The last frame of `harness`, whose context began with [`keep_pictures`].
///
/// # Errors
///
/// The context keeps no pictures, or the frame could not be drawn.
pub fn shot<S>(harness: &Harness<'_, S>) -> Result<Shot, String> {
    let shapes = &harness.output().shapes;
    // What lies over a game's picture has a device of its own.
    let film = shapes.iter().find_map(|own| match &own.shape {
        egui::Shape::Callback(call) => call.callback.downcast_ref::<Call>()?.gpu(),
        _ => None,
    });
    let card = film.map_or_else(Offscreen::new, |gpu| Offscreen::on(Card::of(&gpu)));
    let mut card = card.map_err(|error| error.to_string())?;
    let ctx = &harness.ctx;
    let mut pictures = ctx
        .with_plugin(|kept: &mut Kept| kept.pictures.clone())
        .ok_or("the harness keeps no pictures: its context was set up without `keep_pictures`")?;
    let pixels_per_point = ctx.pixels_per_point();
    let size = ctx.content_rect().size() * pixels_per_point;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a harness's window in pixels"
    )]
    let size = [size.x.round() as u32, size.y.round() as u32];
    let jobs = ctx.tessellate(shapes.clone(), pixels_per_point);
    let canvas = Canvas { size, pixels_per_point };
    let pixels = card.frame(&mut pictures, canvas, &jobs).map_err(|error| error.to_string())?;
    Ok(Shot { size, pixels })
}

#[cfg(test)]
mod tests {
    use egui::{Color32, ColorImage, TextureHandle, TextureOptions, Vec2};

    use super::*;

    /// The pixel at `x`, `y` of the last frame of `harness`.
    fn at<S>(harness: &Harness<'_, S>, x: usize, y: usize) -> [u8; 4] {
        let shot = shot(harness).expect("a picture");
        let width = shot.size[0] as usize;
        shot.pixels[(y * width + x) * 4..][..4].try_into().expect("four bytes")
    }

    #[test]
    fn a_shot_shows_the_pictures_loaded_frames_before_and_those_the_frame_lets_go() {
        let image = |ui: &mut egui::Ui, held: &mut Option<TextureHandle>| {
            if let Some(picture) = held {
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(40.0));
                let layer =
                    egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("over all"));
                egui::Image::new((picture.id(), rect.size())).paint_at(
                    &ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(rect)),
                    rect,
                );
            }
        };
        let mut harness = Harness::builder()
            .with_size([80.0, 60.0])
            .with_context_setup(keep_pictures)
            .build_ui_state(
                move |ui, (held, lets_go): &mut (Option<TextureHandle>, bool)| {
                    image(ui, held);
                    if *lets_go {
                        *held = None;
                    }
                },
                (None, false),
            );
        let green = ColorImage::filled([4, 4], Color32::GREEN);
        let picture = harness.ctx.load_texture("green", green, TextureOptions::LINEAR);
        harness.state_mut().0 = Some(picture);
        harness.run();
        harness.run();
        assert_eq!(at(&harness, 20, 20), [0, 255, 0, 255]);
        harness.state_mut().1 = true;
        harness.step();
        assert_eq!(at(&harness, 20, 20), [0, 255, 0, 255], "the frame that lets it go shows it");
        harness.step();
        assert_ne!(at(&harness, 20, 20), [0, 255, 0, 255]);
    }

    #[test]
    fn a_harness_that_keeps_no_pictures_says_so() {
        let harness = Harness::new_ui(|ui| {
            ui.label("Clips");
        });
        assert!(shot(&harness).is_err_and(|why| why.contains("keep_pictures")));
    }
}
