//! A picture or a video the user laid over the game ([`Over`]), drawn by the interface at its place between
//! what add-ons drew.
//!
//! - **The very pixels of an export.** `bsp_gpu::FilmPass` draws it here into a texture and there into the
//!   new video: colours, size, round corners and clear parts come from one pass ([`Stands`]).
//! - **In the page's order**, like a picture of egui's: what the page paints before lies under it and what it
//!   paints later over it. Its texture stands on whole pixels, one of its own on each of the window's, so
//!   nothing is scaled again.
//! - **The window draws it**, on its own thread and only when the picture or the place is another one. So what
//!   is dragged is drawn where the pointer has it, and a paused video changes its size without being
//!   decoded again. Whoever has the pictures only hands them over ([`Over::lay`]).
//! - **A new picture needs no pass of the page** ([`Laid::Next`]): the window draws its moving parts once more
//!   (`crate::live`). The first one does, and so does [`Over::clear`].
//! - The pictures lie on one device. A window that draws with another one shows nothing in their place and
//!   says so ([`Over::is_showing`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_gpu::{
    Colour, FilmBox, FilmPass, FilmPicture, GpuDevice, PictureLease, Sheet, Stands, Still,
};
use bsp_model::units::FrameSize;
use egui::epaint::Mesh;
use egui::{Color32, PaintCallback, Painter, Pos2, Rect, TextureId, pos2};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11ShaderResourceView};
use windows::core::Interface as _;

use crate::platform::Card;
use crate::platform::pipeline::Slot;

/// What is laid over the game.
pub enum Picture {
    /// A picture of a video, with its stream's colours.
    Video(PictureLease, Colour),
    /// A still one, on this device.
    Still(Arc<GpuDevice>, Still),
}

/// What the window has to do for a picture that was handed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Laid {
    /// There was none before: the page has to be drawn.
    New,
    /// Its moving parts have to be (`crate::live::redraws`).
    Next,
}

/// The page's and the player's side of one (module doc).
#[derive(Clone)]
pub struct Over(Arc<Shared>);

struct Shared {
    number: u64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    picture: Option<Picture>,
    /// What the window's thread drew of it.
    drawn: Option<Drawn>,
    /// The address of the device the page was drawn with last.
    window: usize,
}

/// A picture as it was drawn.
struct Drawn {
    pass: FilmPass,
    sheet: Sheet,
    place: Placed,
    /// It is still the one that was handed over last.
    is_current: bool,
}

/// Where one stands in a page: in pixels of the window, and the whole pixels around that.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    stands: Stands,
    around: FilmBox,
}

/// What a page paints for one, for the painter to find.
pub(crate) struct Call {
    over: Over,
    placed: Placed,
}

impl Default for Over {
    fn default() -> Self {
        Self::new()
    }
}

impl Over {
    pub fn new() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        Self(Arc::new(Shared { number, state: Mutex::default() }))
    }

    /// Paints it at `rect`, which it fills, with corners of `radius`, cut at the painter's clip.
    pub fn show(&self, painter: &Painter, rect: Rect, radius: f32) {
        let ctx = painter.ctx();
        let scale = ctx.pixels_per_point();
        let Some(placed) = Placed::of((rect, radius), scale, ctx.viewport_rect().size() * scale)
        else {
            return;
        };
        let around = placed.rect(scale);
        let call = Call { over: self.clone(), placed };
        painter.add(PaintCallback { rect: around, callback: Arc::new(call) });
        // A mesh, because the edges of a shape are softened.
        let mut mesh = Mesh::with_texture(self.id());
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        mesh.add_rect_with_uv(around, whole, Color32::WHITE);
        painter.add(mesh);
    }

    /// Under what the painter finds its texture; films have the other half of the numbers.
    pub(crate) fn id(&self) -> TextureId {
        TextureId::User(self.0.number | 1 << 63)
    }

    /// Hands over the picture that shows from now on.
    pub fn lay(&self, picture: Picture) -> Laid {
        let mut state = self.0.lock();
        if let Some(drawn) = &mut state.drawn {
            drawn.is_current = false;
        }
        match state.picture.replace(picture) {
            Some(_) => Laid::Next,
            None => Laid::New,
        }
    }

    /// Nothing shows until the next picture; whether something did, so that the page has to be drawn.
    pub fn clear(&self) -> bool {
        let mut state = self.0.lock();
        state.drawn = None;
        state.picture.take().is_some()
    }

    /// Whether there is a picture to see, which the window can draw (module doc).
    pub fn is_showing(&self) -> bool {
        let state = self.0.lock();
        state
            .picture
            .as_ref()
            .is_some_and(|picture| address(picture.gpu().device()) == state.window)
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Whoever panicked left one with a picture or without.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Picture {
    fn gpu(&self) -> &Arc<GpuDevice> {
        match self {
            Self::Video(lease, _) => lease.device(),
            Self::Still(gpu, _) => gpu,
        }
    }

    fn film(&self) -> FilmPicture<'_> {
        match self {
            Self::Video(lease, colour) => FilmPicture::Video(lease, *colour),
            Self::Still(_, still) => FilmPicture::Still(still),
        }
    }
}

impl Placed {
    /// Of a film at `rect` with corners of `radius`, both in points, `scale` pixels each, on a window of `size`
    /// pixels; none where nothing of it stands there.
    fn of((rect, radius): (Rect, f32), scale: f32, size: egui::Vec2) -> Option<Self> {
        let corner = (rect.min.to_vec2() * scale).into();
        let stands = Stands { corner, size: (rect.size() * scale).into(), radius: radius * scale };
        // A box with even sides may end a pixel beside an odd window.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a window's")]
        let even = |side: f32| (side.round().max(0.0) as u32).next_multiple_of(2);
        let around = stands.on(FrameSize::new(even(size.x), even(size.y)))?;
        Some(Self { stands, around })
    }

    /// The whole pixels around it, in points.
    #[expect(clippy::cast_precision_loss, reason = "a window has at most 16384 pixels a side")]
    fn rect(&self, scale: f32) -> Rect {
        let [left, top] = self.around.origin.map(|at| at as f32 / scale);
        let FrameSize { width, height } = self.around.size;
        let size = egui::vec2(width as f32, height as f32) / scale;
        Rect::from_min_size(pos2(left, top), size)
    }
}

impl Call {
    /// The device its picture lies on.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn gpu(&self) -> Option<Arc<GpuDevice>> {
        self.over.0.lock().picture.as_ref().map(|own| Arc::clone(own.gpu()))
    }

    /// Its picture for a frame of `card`, drawn where the page painted it if it is not there yet; the
    /// number the painter looks for comes with it.
    pub(crate) fn view(&self, card: &Card) -> Option<(TextureId, Slot<ID3D11ShaderResourceView>)> {
        let mut state = self.over.0.lock();
        let state = &mut *state;
        state.window = address(&card.device);
        let picture = state.picture.as_ref();
        let picture = picture.filter(|own| address(own.gpu().device()) == state.window)?;
        let is_there = |drawn: &Drawn| drawn.is_current && drawn.place == self.placed;
        if !state.drawn.as_ref().is_some_and(is_there) {
            let last = state.drawn.take();
            // The window hears itself of a device that is lost.
            let drawn = draw(picture, self.placed, last)
                .inspect_err(|error| tracing::warn!(%error, "a film over the game is not drawn"));
            state.drawn = drawn.ok();
        }
        let view = state.drawn.as_ref()?.sheet.view().clone();
        Some((self.over.id(), [Some(view)]))
    }
}

fn address(device: &ID3D11Device) -> usize {
    device.as_raw() as usize
}

/// Draws `picture` at `place`, with what the `last` one was drawn with where that still fits.
fn draw(picture: &Picture, place: Placed, last: Option<Drawn>) -> Result<Drawn, bsp_gpu::GpuError> {
    let gpu = picture.gpu();
    let (pass, sheet) = last.map(|last| (last.pass, last.sheet)).unzip();
    let mut pass = pass.map_or_else(|| FilmPass::new(gpu), Ok)?;
    let sheet = sheet.filter(|sheet| sheet.size() == place.around.size);
    let sheet = sheet.map_or_else(|| Sheet::new(gpu, place.around.size), Ok)?;
    pass.draw(gpu, picture.film(), (&place.stands, place.around), &sheet)?;
    Ok(Drawn { pass, sheet, place, is_current: true })
}

#[cfg(test)]
mod tests {
    use bsp_gpu::PictureFormat;
    use egui::epaint::ClippedPrimitive;
    use egui::{Context, LayerId, RawInput, vec2};

    use super::*;
    use crate::canvas::Canvas;
    use crate::films::Films;
    use crate::films::tests::gpu;
    use crate::platform::offscreen::Offscreen;

    const CANVAS: Canvas = Canvas { size: [64, 64], pixels_per_point: 1.0 };

    /// Red, green, blue and alpha from 0 to 1, the colours weighted with it.
    type Pixel = [f32; 4];

    /// What stands in the page, the lowest first.
    enum Item<'a> {
        /// What an add-on drew: one colour on whole pixels.
        Drawn(Rect, Color32),
        Film(&'a Over, Rect, f32),
    }

    /// A page of `items` as egui makes it, `scale` pixels to a point.
    fn page(items: &[Item<'_>], scale: f32) -> Vec<ClippedPrimitive> {
        let ctx = Context::default();
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(64.0, 64.0) / scale)),
            ..RawInput::default()
        };
        let viewport = input.viewports.entry(input.viewport_id).or_default();
        viewport.native_pixels_per_point = Some(scale);
        let mut out = ctx.run_ui(input, |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            for item in items {
                match item {
                    Item::Drawn(rect, colour) => {
                        let mut mesh = Mesh::default();
                        mesh.add_colored_rect(*rect, *colour);
                        painter.add(mesh);
                    }
                    Item::Film(over, rect, radius) => over.show(&painter, *rect, *radius),
                }
            }
        });
        // Its letters: nothing on the page has any.
        out.textures_delta.clear();
        assert!((out.pixels_per_point - scale).abs() < f32::EPSILON);
        ctx.tessellate(out.shapes, scale)
    }

    fn pixels(gpu: &GpuDevice, jobs: &[ClippedPrimitive], scale: f32) -> Vec<u8> {
        let mut card = Offscreen::on(Card::of(gpu)).expect("a painter");
        let canvas = Canvas { pixels_per_point: scale, ..CANVAS };
        // Its own pictures are not there, and nothing on the page is of one.
        let mut fonts = egui::TexturesDelta::default();
        let white = egui::ColorImage::filled([1, 1], Color32::WHITE);
        let white = egui::epaint::ImageDelta::full(white, egui::TextureOptions::NEAREST);
        fonts.push(TextureId::default(), white);
        card.frame(&mut fonts, canvas, jobs).expect("a picture")
    }

    /// How much of the pixel around `at` a rounded rectangle covers.
    fn covered(at: Pos2, rect: Rect, radius: f32) -> f32 {
        let past = (at - rect.center()).abs() - (rect.size() / 2.0 - vec2(radius, radius));
        let outside = past.max(egui::Vec2::ZERO).length() + past.max_elem().min(0.0) - radius;
        (0.5 - outside).clamp(0.0, 1.0)
    }

    /// `layers` over nothing, the lowest first, each its colour and how much of a pixel it covers.
    fn stacked(layers: &[(Pixel, &dyn Fn(Pos2) -> f32)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (y, x) in (0..64_u8).flat_map(|y| (0..64_u8).map(move |x| (y, x))) {
            let at = pos2(f32::from(x) + 0.5, f32::from(y) + 0.5);
            let mut pixel = [0.0_f32; 4];
            for (colour, share) in layers {
                let own = colour.map(|value| value * share(at));
                pixel = std::array::from_fn(|c| own[c] + pixel[c] * (1.0 - own[3]));
            }
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a share")]
            bytes.extend(pixel.map(|value| (value * 255.0).round() as u8));
        }
        bytes
    }

    /// A video of one colour, whose samples come to `[1, 0, 0]` in BT.709.
    fn red(gpu: &Arc<GpuDevice>) -> Picture {
        let mut samples = vec![63; 32 * 18];
        samples.extend([102, 240].repeat(16 * 9));
        let size = FrameSize::new(32, 18);
        let lease = PictureLease::of_samples(gpu, PictureFormat::Nv12, size, &samples);
        Picture::Video(lease.expect("a texture"), Colour::RECORDED)
    }

    /// A still of one colour that lets half of what lies under it through.
    fn glass(gpu: &Arc<GpuDevice>) -> Picture {
        let still = Still::new(gpu, FrameSize::new(4, 4), &[0, 0, 255, 128].repeat(16));
        Picture::Still(Arc::clone(gpu), still.expect("a texture"))
    }

    fn apart(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().expect("pixels")
    }

    /// The scene of the plan's proof: a key of an add-on, a see-through picture between two pixels and a video
    /// with round corners half over both; then the other way round.
    #[test]
    fn films_and_drawings_lie_over_each_other_in_the_users_order() {
        let gpu = gpu();
        let (video, logo) = (Over::new(), Over::new());
        assert_eq!((video.lay(red(&gpu)), logo.lay(glass(&gpu))), (Laid::New, Laid::New));
        let key = Rect::from_min_max(pos2(8.0, 8.0), pos2(40.0, 40.0));
        let on = Rect::from_min_size(pos2(24.5, 20.25), vec2(36.0, 20.25));
        let through = Rect::from_min_size(pos2(4.3, 28.6), vec2(41.4, 20.0));
        let half = 128.0 / 255.0;
        for scale in [1.0, 1.25, 2.0] {
            // The same place in pixels, whatever a point has of them.
            let points = |rect: Rect| rect / scale;
            let items = [
                Item::Drawn(points(key), Color32::GREEN),
                Item::Film(&logo, points(through), 0.0),
                Item::Film(&video, points(on), 7.0 / scale),
            ];
            let layers: [(Pixel, &dyn Fn(Pos2) -> f32); 3] = [
                ([0.0, 1.0, 0.0, 1.0], &|at| covered(at, key, 0.0)),
                ([0.0, 0.0, half, half], &|at| covered(at, through, 0.0)),
                ([1.0, 0.0, 0.0, 1.0], &|at| covered(at, on, 7.0)),
            ];
            let made = pixels(&gpu, &page(&items, scale), scale);
            let step = apart(&made, &stacked(&layers));
            assert!(step <= 2, "the video on top, {scale} pixels to a point: {step} codes");
            let (mut items, mut layers) = (items, layers);
            items.reverse();
            layers.reverse();
            let made = pixels(&gpu, &page(&items, scale), scale);
            let step = apart(&made, &stacked(&layers));
            assert!(step <= 2, "the key on top, {scale} pixels to a point: {step} codes");
        }
    }

    /// The page is as it was; the window draws what covers the film once more.
    #[test]
    fn a_new_picture_shows_without_a_pass_of_the_page_and_none_leaves_its_place_empty() {
        let gpu = gpu();
        let over = Over::new();
        let at = Rect::from_min_max(pos2(16.0, 16.0), pos2(48.0, 34.0));
        let jobs = page(&[Item::Film(&over, at, 0.0)], 1.0);
        let middle =
            |jobs: &[ClippedPrimitive]| pixels(&gpu, jobs, 1.0)[(24 * 64 + 32) * 4..][..4].to_vec();
        let moving = || {
            let films = Films::of(&Card::of(&gpu), CANVAS, &jobs);
            let [area] = films.moving[..] else { panic!("one film: {:?}", films.moving) };
            let area = area.map(|area| [area.left, area.top, area.right, area.bottom]);
            (area, films.lacks_one)
        };
        assert_eq!((middle(&jobs), moving()), (vec![0; 4], (None, false)), "its time has not come");
        assert_eq!(over.lay(red(&gpu)), Laid::New);
        assert!(apart(&middle(&jobs), &[255, 0, 0, 255]) <= 1 && over.is_showing());
        assert_eq!(moving(), (Some([16, 16, 48, 34]), false));
        assert_eq!(over.lay(glass(&gpu)), Laid::Next);
        assert_eq!(middle(&jobs), [0, 0, 128, 128]);
        assert!(over.clear() && !over.clear(), "the page hears of it once");
        assert_eq!((middle(&jobs), over.is_showing()), (vec![0; 4], false));
    }

    /// Dragged while the video stands still: nobody hands the picture over again.
    #[test]
    fn a_film_that_is_moved_or_sized_is_drawn_where_the_page_has_it() {
        let gpu = gpu();
        let over = Over::new();
        over.lay(red(&gpu));
        for (from, size, radius) in [
            ([3.0, 5.0], [32.0, 18.0], 0.0),
            ([3.5, 5.0], [32.0, 18.0], 0.0),
            ([20.25, 30.0], [40.0, 22.5], 6.0),
            ([-10.0, 50.0], [32.0, 18.0], 4.0),
        ] {
            let at = Rect::from_min_size(from.into(), size.into());
            let made = pixels(&gpu, &page(&[Item::Film(&over, at, radius)], 1.0), 1.0);
            let expected = stacked(&[([1.0, 0.0, 0.0, 1.0], &|to| covered(to, at, radius))]);
            assert!(apart(&made, &expected) <= 2, "{at:?}");
        }
        // The window draws with another device, until its pictures come from there.
        let other = crate::films::tests::gpu();
        let at = Rect::from_min_size(Pos2::ZERO, vec2(32.0, 18.0));
        let jobs = page(&[Item::Film(&over, at, 0.0)], 1.0);
        assert_eq!(pixels(&other, &jobs, 1.0)[..4], [0; 4]);
        assert!(!over.is_showing());
    }
}
