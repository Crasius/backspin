//! Where decoded frames are drawn: the frame's place in the caller's rect ([`contain`]), the
//! shared picture handle ([`Picture`]) and the [`Surface`] that uploads and paints it.
//!
//! - **Contain (UL-11).** The frame keeps the clip's own aspect inside the rect the caller gives:
//!   as large as fits, centred, nothing drawn outside it and no bars painted around it; the page
//!   behind shows there. The place comes from the caller's layout, never from the media, so a clip
//!   that loads does not move anything.
//! - **[`GlSurface`]** uploads a new picture into the renderer (`platform::gl`) inside an
//!   `egui_glow` paint callback, so the GL work runs on the UI thread at paint time in egui's own
//!   context. The renderer is made at the first paint and freed by a last 1x1 callback when the
//!   player releases it. A surface dropped without a release leaves its renderer to the next paint
//!   callback of any surface, which frees it (UM-02): no GL object outlives its clip by more than a
//!   frame of another player.
//! - **Pictures** are frames in system memory or NVDEC's frames in video memory (`bsp_decode`)
//!   behind an `Arc`: the step ring and the pending upload hold the same picture without copying
//!   5 MB per 1440p frame. bsp-media's `Frame` is `Send` but not `Sync`, so a mutex is what lets two
//!   owners on one thread share it; it is locked only for an upload. After the upload the surface
//!   drops its handle, so the texture is the only copy of the pixels (UM-04); a GPU frame's buffer
//!   then goes back to its clip's pool.
//!
//! The tests use a recording surface (no GL, no window); kittest never runs paint callbacks.

use std::sync::{Arc, Mutex, PoisonError};

use bsp_media::Frame;
use bsp_media::PictureInfo;
use eframe::egui_glow::CallbackFn;
use egui::{PaintCallback, Painter, Rect, Vec2};

use crate::platform::gl::YuvRenderer;
use bsp_decode::VideoFrame;

#[cfg(feature = "test-support")]
mod samples;
#[cfg(feature = "test-support")]
pub use samples::Samples;

/// Where a picture's pixels are.
enum Content {
    /// A frame in system memory (AMF, oneVPL, the tests' pattern backend).
    Host(Mutex<Frame>),
    /// NVDEC's frame in video memory.
    Video(VideoFrame),
}

/// A decoded picture shared by the step ring and the surface (module doc).
#[derive(Clone)]
pub struct Picture {
    content: Arc<Content>,
    colour: Colour,
    index: usize,
}

impl Picture {
    /// Sample `index`'s frame in system memory.
    pub(crate) fn host(frame: Frame, colour: Colour, index: usize) -> Self {
        Self { content: Arc::new(Content::Host(Mutex::new(frame))), colour, index }
    }

    /// Sample `index`'s frame in video memory.
    pub(crate) fn video(frame: VideoFrame, colour: Colour, index: usize) -> Self {
        Self { content: Arc::new(Content::Video(frame)), colour, index }
    }

    /// The video sample the picture shows.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Whether the picture lies in video memory (NVDEC's).
    pub fn in_video_memory(&self) -> bool {
        matches!(*self.content, Content::Video(_))
    }

    pub fn colour(&self) -> &Colour {
        &self.colour
    }

    /// The picture's samples, read back from video memory when it lies there.
    #[cfg(feature = "test-support")]
    pub fn samples(&self) -> Samples {
        samples::read(&self.content)
    }

    /// Puts the picture into the renderer's textures.
    fn upload(&self, gl: &eframe::glow::Context, renderer: &mut YuvRenderer) -> Result<(), String> {
        match &*self.content {
            Content::Host(frame) => {
                let frame = frame.lock().unwrap_or_else(PoisonError::into_inner);
                renderer.upload(gl, &frame, &self.colour)
            }
            Content::Video(frame) => renderer.upload_video(gl, frame, &self.colour),
        }
    }
}

/// How a clip's samples become RGB: the matrix and the range of its sequence header.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    /// R from V, G from U, G from V, B from U.
    pub matrix: [f32; 4],
    pub full_range: bool,
}

impl Colour {
    /// BT.709 unless the header says BT.601 or BT.2020; limited range unless flagged full (the
    /// rule of bsp-media's thumbnails).
    pub fn of(info: Option<&PictureInfo>) -> Self {
        let code = info.and_then(|info| info.color).map_or(1, |color| color.matrix);
        let (kr, kb) = match code {
            5 | 6 => (0.299, 0.114),
            9 | 10 => (0.2627, 0.0593),
            _ => (0.2126, 0.0722),
        };
        let kg = 1.0 - kr - kb;
        let matrix = [
            2.0 * (1.0 - kr),
            2.0 * kb * (1.0 - kb) / kg,
            2.0 * kr * (1.0 - kr) / kg,
            2.0 * (1.0 - kb),
        ];
        Self { matrix, full_range: info.is_some_and(|info| info.full_range) }
    }

    /// Luma black, luma range, chroma centre and chroma range in code values of `bit_depth`.
    pub fn range(&self, bit_depth: u8) -> [f32; 4] {
        let scale = f32::from(1u16 << bit_depth.clamp(8, 12).saturating_sub(8));
        if self.full_range {
            let max = 255.0 * scale + (scale - 1.0);
            [0.0, max, 128.0 * scale, max]
        } else {
            [16.0 * scale, 219.0 * scale, 128.0 * scale, 224.0 * scale]
        }
    }
}

/// The largest rect of the clip's aspect (`width` x `height`) inside `rect`, centred.
pub fn contain(rect: Rect, width: u32, height: u32) -> Rect {
    if width == 0 || height == 0 || !rect.is_positive() {
        return Rect::from_center_size(rect.center(), Vec2::ZERO);
    }
    #[expect(clippy::cast_precision_loss, reason = "frame sizes are far below 2^24")]
    let aspect = width as f32 / height as f32;
    let size = if rect.width() / rect.height() > aspect {
        Vec2::new(rect.height() * aspect, rect.height())
    } else {
        Vec2::new(rect.width(), rect.width() / aspect)
    };
    Rect::from_center_size(rect.center(), size)
}

/// The thickest bars beside a contained frame that [`fit`] still covers: two points at a side,
/// the rounding of a panel that is a pixel or two off the clip's aspect (our own number).
pub const SLIVER: f32 = 2.0;

/// The frame of a `width` x `height` clip in `rect` (UL-11): [`contain`], or where that leaves bars
/// thinner than [`SLIVER`] at its sides, the frame of the same aspect that covers `rect` (CSS
/// `object-fit: cover`), cropped by less than a sliver at each side by the caller's clip. A 16:9
/// clip fills a 1138 by 639 picture; a 4:3 or 21:9 clip keeps its bars.
pub fn fit(rect: Rect, width: u32, height: u32) -> Rect {
    let contained = contain(rect, width, height);
    let bars = (rect.size() - contained.size()) / 2.0;
    if !contained.is_positive() || bars.max_elem() >= SLIVER {
        return contained;
    }
    let scale = (rect.width() / contained.width()).max(rect.height() / contained.height());
    Rect::from_center_size(rect.center(), contained.size() * scale)
}

/// Where the player's frames go.
pub trait Surface {
    /// Paints the newest picture into `rect`; `upload` is a new one to upload first.
    fn show(&mut self, painter: &Painter, rect: Rect, upload: Option<Picture>);
    /// Frees the GL objects (and the last picture) at the next paint.
    fn release(&mut self, painter: &Painter);
    /// Asks for the paint work of the last [`Self::release`] again: egui discarded the pass that
    /// carried it. A picture shown since that release stays.
    fn release_again(&mut self, painter: &Painter);
    /// Whether a picture was painted since the last release.
    fn has_picture(&self) -> bool;
}

#[derive(Default)]
struct GlState {
    renderer: Option<YuvRenderer>,
    upload: Option<Picture>,
    uploaded: bool,
    /// The renderer could not be made (no GLSL 1.40); nothing paints. Logged once.
    failed: bool,
}

/// Renderers whose surface was dropped without a release; the next paint callback frees them.
static ORPHANS: Mutex<Vec<YuvRenderer>> = Mutex::new(Vec::new());

/// The app's surface: egui's GL context through paint callbacks (module doc).
#[derive(Default)]
pub struct GlSurface {
    state: Arc<Mutex<GlState>>,
    /// A picture went to the renderer and nothing was released since.
    holding: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // A poisoned lock means a callback panicked mid-paint; its state is still safe to free.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Adds `callback`, which frees a renderer, on `painter`'s layer but clipped to the whole screen:
/// egui runs a callback only when its rect and its clip rect are positive, and a player that is
/// not drawn (`Player::show` with `Rect::NOTHING`) hands over a painter clipped to nothing. Its
/// renderer, and with it the GL interop's hold on the CUDA context, then stayed until the next
/// clip was drawn (UM-02). The callback covers one point of the screen's corner and draws nothing.
fn add_release(painter: &Painter, callback: CallbackFn) {
    let screen = painter.ctx().layer_painter(painter.layer_id());
    let rect = Rect::from_min_size(screen.clip_rect().min, Vec2::splat(1.0));
    screen.add(PaintCallback { rect, callback: Arc::new(callback) });
}

fn free_orphans(gl: &eframe::glow::Context) {
    let orphans = std::mem::take(&mut *lock(&ORPHANS));
    for renderer in orphans {
        renderer.destroy(gl);
    }
}

impl Surface for GlSurface {
    fn show(&mut self, painter: &Painter, rect: Rect, upload: Option<Picture>) {
        if let Some(picture) = upload {
            lock(&self.state).upload = Some(picture);
            self.holding = true;
        }
        // Written so that a rect without a place fails it too: the frame of a player that is not
        // drawn (`Rect::NOTHING`) has no centre, and a comparison with NaN is false.
        let is_drawn = rect.width() >= 1.0 && rect.height() >= 1.0;
        if !self.holding || !is_drawn {
            return;
        }
        let state = Arc::clone(&self.state);
        let callback = CallbackFn::new(move |_info, painter| {
            let gl = painter.gl();
            free_orphans(gl);
            let mut state = lock(&state);
            if state.renderer.is_none() && !state.failed {
                match YuvRenderer::new(gl) {
                    Ok(renderer) => state.renderer = Some(renderer),
                    Err(error) => {
                        tracing::warn!(%error, "player: no video renderer");
                        state.failed = true;
                    }
                }
            }
            let GlState { renderer: Some(renderer), upload, uploaded, .. } = &mut *state else {
                return;
            };
            if let Some(picture) = upload.take() {
                match picture.upload(gl, renderer) {
                    Ok(()) => *uploaded = true,
                    Err(error) => tracing::warn!(%error, "player: frame upload failed"),
                }
            }
            if *uploaded {
                renderer.paint(gl);
            }
        });
        painter.add(PaintCallback { rect, callback: Arc::new(callback) });
    }

    fn release(&mut self, painter: &Painter) {
        let live = {
            let mut state = lock(&self.state);
            // Now, not at paint time: a picture shown after this release must survive it.
            state.upload = None;
            self.holding || state.renderer.is_some()
        };
        self.holding = false;
        if live {
            self.free_at_paint(painter);
        }
    }

    fn release_again(&mut self, painter: &Painter) {
        // The release dropped the picture at once; only the renderer waits for a paint.
        if lock(&self.state).renderer.is_some() {
            self.free_at_paint(painter);
        }
    }

    fn has_picture(&self) -> bool {
        self.holding
    }
}

impl GlSurface {
    /// Adds the paint callback that frees the renderer.
    fn free_at_paint(&self, painter: &Painter) {
        let state = Arc::clone(&self.state);
        let callback = CallbackFn::new(move |_info, painter| {
            let mut state = lock(&state);
            if let Some(renderer) = state.renderer.take() {
                renderer.destroy(painter.gl());
            }
            state.uploaded = false;
        });
        add_release(painter, callback);
    }
}

impl Drop for GlSurface {
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        state.upload = None;
        if let Some(renderer) = state.renderer.take() {
            lock(&ORPHANS).push(renderer);
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{pos2, vec2};

    use super::*;

    #[test]
    fn the_frame_takes_the_clips_aspect_centred_in_the_given_rect() {
        let wide = Rect::from_min_size(pos2(10.0, 20.0), vec2(1000.0, 400.0));
        let frame = contain(wide, 1920, 1080);
        let expected = Rect::from_center_size(wide.center(), vec2(400.0 * 16.0 / 9.0, 400.0));
        assert!(
            (frame.min - expected.min).length() < 1e-3
                && (frame.max - expected.max).length() < 1e-3
        );
        let tall = Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 900.0));
        let frame = contain(tall, 1920, 1080);
        assert_eq!(frame.size(), vec2(320.0, 180.0));
        assert!(tall.contains_rect(frame) && frame.center() == tall.center());
        assert_eq!(contain(tall, 0, 1080).size(), Vec2::ZERO);
    }

    #[test]
    fn a_frame_a_sliver_short_of_its_rect_covers_it_and_any_other_keeps_its_bars() {
        // The picture panel inside its line: 1138 by 639, a 16:9 clip 1136 wide in it.
        let panel = Rect::from_min_size(pos2(17.0, 73.0), vec2(1138.0, 639.0));
        let frame = fit(panel, 1920, 1080);
        assert!((frame.width() / frame.height() - 16.0 / 9.0).abs() < 1e-3, "{frame:?}");
        assert!(frame.contains_rect(panel) && frame.center() == panel.center(), "{frame:?}");
        assert!(frame.height() - panel.height() < 2.0 * SLIVER, "cropped by a sliver: {frame:?}");
        let classic = fit(panel, 1440, 1080);
        assert_eq!(classic, contain(panel, 1440, 1080), "a 4:3 clip keeps its bars");
        let exact = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0));
        assert_eq!(fit(exact, 1920, 1080), exact, "a rect of the clip's aspect");
        assert_eq!(fit(panel, 0, 1080).size(), Vec2::ZERO);
    }

    /// Regression (UM-02): a player that is not drawn (`Player::show` with `Rect::NOTHING`, as a
    /// closed editor's and preview's are) released through a painter clipped to nothing; egui
    /// dropped that callback, and the renderer with the GL interop's hold on NVDEC's CUDA context
    /// stayed until the next clip was drawn.
    #[test]
    fn a_release_from_a_player_not_drawn_reaches_the_renderer() {
        let ctx = egui::Context::default();
        let mut surface = GlSurface { state: Arc::default(), holding: true };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            surface.release(&ui.painter_at(Rect::NOTHING));
        });
        // The font atlas's upload: no renderer takes it here.
        output.textures_delta.clear();
        let painted = ctx.tessellate(output.shapes, output.pixels_per_point);
        let callbacks: Vec<Rect> = painted
            .iter()
            .filter_map(|clipped| match &clipped.primitive {
                egui::epaint::Primitive::Callback(callback) => Some(callback.rect),
                egui::epaint::Primitive::Mesh(_) => None,
            })
            .collect();
        assert_eq!(callbacks.len(), 1, "the release's callback reaches the renderer");
        assert!(callbacks[0].is_positive(), "and the renderer runs it: {callbacks:?}");
        assert!(!surface.has_picture());
    }

    /// Regression: a player that holds a clip but is not drawn (a clip loaded ahead, `Player::show`
    /// with `Rect::NOTHING`) asked for a paint callback in a frame of NaN, which egui dropped after
    /// carrying it through the pass.
    #[test]
    fn a_picture_of_a_player_not_drawn_asks_for_no_paint() {
        let ctx = egui::Context::default();
        let mut surface = GlSurface { state: Arc::default(), holding: true };
        let frame = fit(Rect::NOTHING, 1920, 1080);
        assert!(frame.width().is_nan(), "the frame of no place: {frame:?}");
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            surface.show(&ui.painter_at(Rect::NOTHING), frame, None);
        });
        // The font atlas's upload: no renderer takes it here.
        output.textures_delta.clear();
        let callbacks = output
            .shapes
            .iter()
            .filter(|clipped| matches!(clipped.shape, egui::Shape::Callback(_)))
            .count();
        assert_eq!(callbacks, 0);
        assert!(surface.has_picture(), "the picture stays for the frame that draws it");
    }

    #[test]
    fn bt709_limited_range_matches_the_reference_coefficients() {
        let colour = Colour::of(None);
        let expected = [1.5748, 0.1873, 0.4681, 1.8556];
        assert!(colour.matrix.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-3));
        assert_eq!(colour.range(8), [16.0, 219.0, 128.0, 224.0]);
        assert_eq!(colour.range(10), [64.0, 876.0, 512.0, 896.0]);
        let full = Colour { full_range: true, ..colour };
        assert_eq!(full.range(10), [0.0, 1023.0, 512.0, 1023.0]);
    }
}
