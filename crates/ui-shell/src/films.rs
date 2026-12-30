//! The films of a frame ([`Films`]), between the page that painted them, the painter and the desktop's
//! tree.

use egui::TextureId;
use egui::epaint::{ClippedPrimitive, Primitive};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;

use crate::canvas::Canvas;
use crate::film::{Film, Showing};
use crate::platform::Card;
use crate::platform::pipeline::Slot;
use crate::platform::tree::Standing;

/// The films of a frame, each asked once what it shows: a player's thread may change that between two
/// looks.
#[derive(Default)]
pub(crate) struct Films {
    /// The hole of each of the frame's callbacks, in order.
    pub(crate) holes: Vec<Option<RECT>>,
    /// The films below the interface, the lowest first.
    pub(crate) below: Vec<Standing>,
    within: Vec<(TextureId, Slot<ID3D11ShaderResourceView>)>,
}

impl Films {
    pub(crate) fn of(card: &Card, canvas: Canvas, jobs: &[ClippedPrimitive]) -> Self {
        let mut films = Self::default();
        for job in jobs {
            let Primitive::Callback(call) = &job.primitive else { continue };
            let Some(film) = call.callback.downcast_ref::<Film>() else {
                tracing::warn!("a paint callback this painter does not know");
                films.holes.push(None);
                continue;
            };
            let place =
                canvas.whole(call.rect).zip(canvas.area(call.rect.intersect(job.clip_rect)));
            films.meet(card, film, place);
        }
        films
    }

    /// Takes a film whose whole picture and shown part have `place`, if anything of it shows.
    fn meet(&mut self, card: &Card, film: &Film, place: Option<(RECT, RECT)>) {
        let room = |(whole, _): (RECT, RECT)| {
            [whole.right - whole.left, whole.bottom - whole.top].map(i32::cast_unsigned)
        };
        let hole = match place.and_then(|place| film.seen(room(place)).zip(Some(place))) {
            Some((Showing::Below(content), (whole, area))) => {
                self.below.push(Standing { content, whole, area });
                Some(area)
            }
            // A view of another device cannot be drawn with; the player follows the window's.
            Some((Showing::Within { view, card: own }, _)) if own.device == card.device => {
                self.within.push((film.id(), view));
                None
            }
            _ => None,
        };
        self.holes.push(hole);
    }

    /// The picture of the film within the interface that has `id`.
    pub(crate) fn view(&self, id: TextureId) -> Option<&Slot<ID3D11ShaderResourceView>> {
        self.within.iter().find(|(own, _)| *own == id).map(|(_, view)| view)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bsp_gpu::{GpuDevice, PictureFormat, PictureLease};
    use bsp_model::units::FrameSize;
    use egui::{Color32, CornerRadius, LayerId, RawInput, Rect, pos2};

    use super::*;
    use crate::film::{Colours, Place, Projected, Projector};
    use crate::platform::offscreen::Offscreen;

    /// BT.709 in the limited range, as every clip of ours.
    const BT709: Colours = Colours {
        range: [16.0, 219.0, 128.0, 224.0],
        weights: [1.5748, 0.187_324, 0.468_124, 1.8556],
    };
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const NOTHING: [u8; 4] = [0; 4];
    const CANVAS: Canvas = Canvas { size: [64, 64], pixels_per_point: 1.0 };

    fn square(from: f32, to: f32) -> Rect {
        Rect::from_min_max(pos2(from, from), pos2(to, to))
    }

    fn gpu() -> Arc<GpuDevice> {
        bsp_gpu::software_device().expect("Windows' software renderer")
    }

    /// A picture of one colour, 32 by 32.
    fn picture(gpu: &Arc<GpuDevice>, [y, u, v]: [u8; 3]) -> PictureLease {
        let mut samples = vec![y; 32 * 32];
        samples.extend([u, v].repeat(16 * 16));
        PictureLease::of_samples(gpu, PictureFormat::Nv12, FrameSize::new(32, 32), &samples)
            .expect("a texture")
    }

    fn show(on: &mut Projector, gpu: &Arc<GpuDevice>, colour: [u8; 3]) -> Projected {
        on.show(&picture(gpu, colour), &BT709).expect("it draws")
    }

    /// The pixels of a page that paints `film` at `rect`, cut at `clip`, on red and below a blue square.
    fn page(
        gpu: &GpuDevice,
        film: &Film,
        (rect, clip): (Rect, Rect),
    ) -> impl Fn(usize, usize) -> [u8; 4] + use<> {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            painter.rect_filled(square(0.0, 64.0), 0, Color32::RED);
            film.show(&painter.with_clip_rect(clip), rect, CornerRadius::ZERO);
            painter.rect_filled(square(28.0, 36.0), 0, Color32::BLUE);
        });
        let jobs = ctx.tessellate(out.shapes, 1.0);
        let mut card = Offscreen::on(Card::of(gpu)).expect("a painter");
        let pixels = card.frame(&mut out.textures_delta, CANVAS, &jobs).expect("a picture");
        move |x, y| pixels[(y * 64 + x) * 4..][..4].try_into().expect("four bytes")
    }

    #[test]
    fn a_film_below_shows_through_a_hole_with_what_is_painted_later_above_it() {
        let (gpu, film) = (gpu(), Film::new(Place::Below));
        let at = (square(16.0, 48.0), square(0.0, 40.0));
        let mut on = film.projector().expect("an event");
        assert_eq!(page(&gpu, &film, at)(20, 20), RED, "no hole before there is a picture");
        assert_eq!(
            show(&mut on, &gpu, [128, 128, 128]),
            Projected::New,
            "the page has to be drawn"
        );
        assert_eq!(show(&mut on, &gpu, [129, 128, 128]), Projected::Next, "and not again");
        let pixel = page(&gpu, &film, at);
        assert_eq!(pixel(4, 4), RED, "the interface");
        assert_eq!(pixel(20, 20), NOTHING, "the hole");
        assert_eq!(pixel(32, 32), BLUE, "what lies over the picture");
        assert_eq!(pixel(44, 44), RED, "the hole ends at its clip rectangle");
        film.clear();
        assert_eq!(page(&gpu, &film, at)(20, 20), RED, "its clip closed");
    }

    /// The matrix and the range of the clip, on every edge of the colours.
    #[test]
    fn a_film_within_is_drawn_in_the_colours_of_its_clip() {
        let (gpu, film) = (gpu(), Film::new(Place::Within));
        let mut on = film.projector().expect("an event");
        for (samples, expected) in [
            ([16, 128, 128], [0, 0, 0]),
            ([235, 128, 128], [255, 255, 255]),
            ([126, 128, 128], [128, 128, 128]),
            ([63, 102, 240], [255, 0, 0]),
            ([173, 42, 26], [0, 255, 0]),
            ([32, 240, 118], [0, 0, 255]),
        ] {
            assert_eq!(show(&mut on, &gpu, samples), Projected::New, "each needs a frame");
            let pixel = page(&gpu, &film, (square(16.0, 48.0), square(0.0, 64.0)));
            let [r, g, b, a] = pixel(20, 20);
            let is_near = [r, g, b].iter().zip(expected).all(|(is, was)| is.abs_diff(was) <= 1);
            assert!(is_near && a == 255, "{samples:?}: {r} {g} {b} {a}, not {expected:?}");
        }
    }

    /// Regression: the pictures of a clip that closed came into the place of the next one.
    #[test]
    fn a_picture_that_comes_after_its_clip_closed_shows_nowhere() {
        let (gpu, film) = (gpu(), Film::new(Place::Below));
        let mut late = film.projector().expect("an event");
        let mut next = film.projector().expect("an event");
        assert_eq!(show(&mut late, &gpu, [128; 3]), Projected::Gone);
        assert!(!film.is_showing());
        assert_eq!(show(&mut next, &gpu, [128; 3]), Projected::New);
        late.let_go();
        assert!(film.is_showing(), "the late one lets go of its own only");
    }
}
