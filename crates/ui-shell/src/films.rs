//! What stands in a frame beside egui's own shapes ([`Films`]): the films, between the page that painted
//! them, the painter and the desktop's tree, and the parts of the page that move by themselves
//! ([`moves`]): those that ask to (`crate::live`), and every picture of a film within the page, which so
//! needs no pass of it.

use egui::epaint::{ClippedPrimitive, Primitive};
use egui::{PaintCallback, TextureId};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;

use crate::canvas::{self, Canvas};
use crate::film::{Film, Place, Showing};
use crate::live::Live;
use crate::over;
use crate::platform::Card;
use crate::platform::pipeline::Slot;
use crate::platform::tree::Standing;

/// Each film and each moving part is asked once a frame what it shows: another thread may change that
/// between two looks.
#[derive(Default)]
pub(crate) struct Films {
    /// What each of the frame's callbacks draws, in order.
    pub(crate) calls: Vec<Call>,
    /// The films below the interface, the lowest first.
    pub(crate) below: Vec<Standing>,
    within: Vec<(TextureId, Slot<ID3D11ShaderResourceView>)>,
    /// The page has a film that has no picture yet.
    pub(crate) lacks_one: bool,
    /// What the parts that move by themselves cover now, if they show anything.
    pub(crate) moving: Option<RECT>,
}

/// Whether what `call` painted may change without the page.
pub(crate) fn moves(call: &PaintCallback) -> bool {
    let is_within = |film: &Film| film.place() == Place::Within;
    call.callback.is::<Live>()
        || call.callback.is::<over::Call>()
        || call.callback.downcast_ref::<Film>().is_some_and(is_within)
}

/// What a callback of the page draws in its place.
pub(crate) enum Call {
    Nothing,
    /// A film below shows here.
    Hole(RECT),
    Live(Vec<ClippedPrimitive>),
}

impl Films {
    pub(crate) fn of(card: &Card, canvas: Canvas, jobs: &[ClippedPrimitive]) -> Self {
        let mut films = Self::default();
        for job in jobs {
            let Primitive::Callback(call) = &job.primitive else { continue };
            let drawn = if let Some(film) = call.callback.downcast_ref::<Film>() {
                let area = canvas.area(call.rect.intersect(job.clip_rect));
                films.meet(card, film, canvas.whole(call.rect).zip(area))
            } else if let Some(live) = call.callback.downcast_ref::<Live>() {
                let clip = call.rect.intersect(job.clip_rect);
                let drawn = live.drawn(clip, canvas.pixels_per_point);
                films.moves_at(covered(&drawn, canvas));
                Call::Live(drawn)
            } else if let Some(over) = call.callback.downcast_ref::<over::Call>() {
                // One without a picture is not missed: its time may not have come.
                let area = canvas.area(call.rect.intersect(job.clip_rect));
                if let Some(view) = area.and_then(|_| over.view(card)) {
                    films.within.push(view);
                    films.moves_at(area);
                }
                Call::Nothing
            } else {
                tracing::warn!("a paint callback this painter does not know");
                Call::Nothing
            };
            films.calls.push(drawn);
        }
        films
    }

    /// Something at `area` moves by itself.
    fn moves_at(&mut self, area: Option<RECT>) {
        self.moving = area.map(|own| canvas::around(self.moving, own)).or(self.moving);
    }

    /// Takes a film whose whole picture and shown part have `place`, if anything of it shows.
    fn meet(&mut self, card: &Card, film: &Film, place: Option<(RECT, RECT)>) -> Call {
        let room = |(whole, _): (RECT, RECT)| {
            [whole.right - whole.left, whole.bottom - whole.top].map(i32::cast_unsigned)
        };
        let Some(place) = place else { return Call::Nothing };
        match film.seen(card, room(place)) {
            Some(Showing::Below(content)) => {
                let (whole, area) = place;
                self.below.push(Standing { content, whole, area });
                return Call::Hole(area);
            }
            Some(Showing::Within { view, card: own }) if own.device == card.device => {
                self.within.push((film.id(), view));
                self.moves_at(Some(place.1));
            }
            // A view of another device cannot be drawn with; the player follows the window's.
            Some(Showing::Within { .. }) | None => self.lacks_one = true,
        }
        Call::Nothing
    }

    /// The picture of what is within the interface under `id`.
    pub(crate) fn view(&self, id: TextureId) -> Option<&Slot<ID3D11ShaderResourceView>> {
        self.within.iter().find(|(own, _)| *own == id).map(|(_, view)| view)
    }
}

/// What the shapes of a part cover of `canvas`, if anything.
fn covered(jobs: &[ClippedPrimitive], canvas: Canvas) -> Option<RECT> {
    let each = jobs.iter().filter_map(|job| {
        let Primitive::Mesh(mesh) = &job.primitive else { return None };
        // A point more, so no rounding cuts an edge.
        canvas.area(mesh.calc_bounds().expand(1.0).intersect(job.clip_rect))
    });
    each.reduce(|all, own| canvas::around(Some(all), own))
}

#[cfg(test)]
pub(crate) mod tests {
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

    pub(crate) fn gpu() -> Arc<GpuDevice> {
        bsp_gpu::software_device().expect("Windows' software renderer")
    }

    /// A picture of one colour, 32 by 32.
    pub(crate) fn picture(gpu: &Arc<GpuDevice>, [y, u, v]: [u8; 3]) -> PictureLease {
        let mut samples = vec![y; 32 * 32];
        samples.extend([u, v].repeat(16 * 16));
        PictureLease::of_samples(gpu, PictureFormat::Nv12, FrameSize::new(32, 32), &samples)
            .expect("a texture")
    }

    pub(crate) fn show(on: &mut Projector, gpu: &Arc<GpuDevice>, colour: [u8; 3]) -> Projected {
        on.wait(None);
        on.show(&picture(gpu, colour), &BT709).expect("it draws")
    }

    /// The pixels of a page that paints `film` at `rect`, cut at `clip`, on red and below a blue square.
    fn page(
        gpu: &GpuDevice,
        film: &Film,
        (rect, clip): (Rect, Rect),
    ) -> impl Fn(usize, usize) -> [u8; 4] + use<> {
        let (jobs, mut letters) = jobs(film, (rect, clip));
        let mut card = Offscreen::on(Card::of(gpu)).expect("a painter");
        let pixels = card.frame(&mut letters, CANVAS, &jobs).expect("a picture");
        move |x, y| pixels[(y * 64 + x) * 4..][..4].try_into().expect("four bytes")
    }

    fn jobs(
        film: &Film,
        (rect, clip): (Rect, Rect),
    ) -> (Vec<ClippedPrimitive>, egui::TexturesDelta) {
        let ctx = egui::Context::default();
        let out = ctx.run_ui(RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            painter.rect_filled(square(0.0, 64.0), 0, Color32::RED);
            film.show(&painter.with_clip_rect(clip), rect, CornerRadius::ZERO);
            painter.rect_filled(square(28.0, 36.0), 0, Color32::BLUE);
        });
        (ctx.tessellate(out.shapes, 1.0), out.textures_delta)
    }

    /// What of such a page is drawn again without it.
    fn moving(gpu: &GpuDevice, film: &Film, at: (Rect, Rect)) -> Option<[i32; 4]> {
        let (jobs, mut letters) = jobs(film, at);
        letters.clear();
        let films = Films::of(&Card::of(gpu), CANVAS, &jobs);
        films.moving.map(|area| [area.left, area.top, area.right, area.bottom])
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
        assert_eq!(moving(&gpu, &film, at), None, "the desktop changes its pictures");
        film.clear();
        assert_eq!(page(&gpu, &film, at)(20, 20), RED, "its clip closed");
    }

    /// It is asked anew for each frame of the same shapes, stands in the page's order and fades with it, and
    /// each shape is cut where it says.
    #[test]
    fn a_part_that_moves_is_drawn_where_it_is_now() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let (gpu, ctx) = (gpu(), egui::Context::default());
        let left = Arc::new(AtomicU32::new(0));
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let mut painter = ui.ctx().layer_painter(LayerId::background());
            painter.rect_filled(square(0.0, 64.0), 0, Color32::RED);
            let left = Arc::clone(&left);
            painter.set_opacity(0.5);
            crate::live::paint_cut(&painter, square(0.0, 64.0), move || {
                let from = f32::from(u8::try_from(left.load(Ordering::Relaxed)).expect("a place"));
                let at = Rect::from_min_max(pos2(from, 0.0), pos2(from + 16.0, 64.0));
                let cut = Rect::from_min_max(pos2(0.0, 0.0), pos2(64.0, 48.0));
                vec![(cut, egui::Shape::rect_filled(at, 0, Color32::BLUE))]
            });
            painter.set_opacity(1.0);
            painter.rect_filled(square(28.0, 36.0), 0, Color32::BLUE);
        });
        let jobs = ctx.tessellate(out.shapes, 1.0);
        let mut card = Offscreen::on(Card::of(&gpu)).expect("a painter");
        let half = [127, 0, 128, 255];
        for (place, expected) in [(0, [half, RED, BLUE]), (24, [RED, half, BLUE])] {
            left.store(place, Ordering::Relaxed);
            let pixels = card.frame(&mut out.textures_delta, CANVAS, &jobs).expect("a picture");
            let at = |x: usize, y: usize| pixels[(y * 64 + x) * 4..][..4].to_vec();
            assert_eq!([at(8, 8), at(32, 8), at(32, 32)], expected.map(Vec::from), "at {place}");
            assert_eq!([at(8, 56), at(32, 56)], [RED; 2].map(Vec::from), "cut, at {place}");
        }
    }

    /// As a galley of many colours is laid out: the shape says its colour.
    #[test]
    fn letters_without_a_colour_fade_like_the_rest_of_a_part() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let mut painter = ui.ctx().layer_painter(LayerId::background());
            let font = egui::FontId::proportional(20.0);
            let word = painter.layout_no_wrap("By itself".to_owned(), font, Color32::PLACEHOLDER);
            painter.set_opacity(0.5);
            crate::live::paint(&painter, square(0.0, 64.0), move || {
                vec![egui::Shape::galley(pos2(0.0, 0.0), Arc::clone(&word), Color32::BLUE)]
            });
        });
        // No renderer takes the letters here.
        out.textures_delta.clear();
        let calls = out.shapes.iter().filter_map(|own| match &own.shape {
            egui::Shape::Callback(call) => call.callback.downcast_ref::<Live>(),
            _ => None,
        });
        let jobs: Vec<_> = calls.flat_map(|live| live.drawn(square(0.0, 64.0), 1.0)).collect();
        let [ClippedPrimitive { primitive: Primitive::Mesh(letters), .. }] = &jobs[..] else {
            panic!("a word alone");
        };
        let half = Color32::BLUE.gamma_multiply(0.5);
        assert!(letters.vertices.iter().all(|own| own.color == half), "{:?}", letters.vertices[0]);
    }

    /// The matrix and the range of the clip, on every edge of the colours.
    #[test]
    fn a_film_within_is_drawn_in_the_colours_of_its_clip() {
        let (gpu, film) = (gpu(), Film::new(Place::Within));
        let mut on = film.projector().expect("an event");
        let at = (square(16.0, 48.0), square(0.0, 40.0));
        assert_eq!(moving(&gpu, &film, at), None);
        // The first one needs the page, each after it only what moves on it.
        let mut shown = Projected::New;
        for (samples, expected) in [
            ([16, 128, 128], [0, 0, 0]),
            ([235, 128, 128], [255, 255, 255]),
            ([126, 128, 128], [128, 128, 128]),
            ([63, 102, 240], [255, 0, 0]),
            ([173, 42, 26], [0, 255, 0]),
            ([32, 240, 118], [0, 0, 255]),
        ] {
            assert_eq!(show(&mut on, &gpu, samples), shown);
            shown = Projected::Again;
            assert_eq!(moving(&gpu, &film, at), Some([16, 16, 40, 40]));
            let pixel = page(&gpu, &film, at);
            let [r, g, b, a] = pixel(20, 20);
            let is_near = [r, g, b].iter().zip(expected).all(|(is, was)| is.abs_diff(was) <= 1);
            assert!(is_near && a == 255, "{samples:?}: {r} {g} {b} {a}, not {expected:?}");
        }
    }

    /// The window is drawn by Windows' software renderer, or by a card that does not take the clip. The
    /// preview said that it showed, the still went, and nothing stood in its place.
    #[test]
    fn a_film_within_shows_only_where_the_window_draws_with_its_device() {
        let (own, other) = (gpu(), gpu());
        let film = Film::new(Place::Within);
        let mut on = film.projector().expect("an event");
        let at = (square(16.0, 48.0), square(0.0, 64.0));
        let shows = |window: &Arc<GpuDevice>| {
            let pixel = page(window, &film, at)(20, 20);
            (film.is_showing(), pixel == RED)
        };
        assert_eq!(shows(&own), (false, true), "no picture yet");
        assert_eq!(show(&mut on, &other, [235, 128, 128]), Projected::New);
        assert_eq!(shows(&own), (false, true));
        assert_eq!(shows(&other), (true, false));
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
