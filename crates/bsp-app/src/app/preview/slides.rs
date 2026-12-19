//! The hover preview of a clip only on a copy: the cells of its kept strip
//! (`bsp_store::library::strip`), one after the other in a loop, [`DWELL`] seconds each. Nothing
//! is fetched: a clip without a kept strip keeps its stored picture.
//!
//! - **Off the UI thread.** The strip's JPEG is read and decoded on a thread of its own, which
//!   asks for a frame when it is done.
//! - **Memory.** The cells are textures while the pointer rests on the tile (16 cells of 384 by
//!   216 are 5.3 MB) and go when it leaves ([`Slides::release`]).
//! - **Repaints.** One per cell change, asked for the moment the next cell is due.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use bsp_store::library::strip::{self, Strip};
use egui::{Color32, Context, Rect, TextureHandle, TextureOptions, Ui};
use ui_widgets::controls::filmstrip::cover_uv;

/// Seconds a cell shows (our own: long enough to read a picture, short enough that sixteen
/// cells pass in a rest on a tile).
const DWELL: f64 = 0.7;

/// The kept strip of the tile the pointer rests on (module doc).
#[derive(Default)]
pub(super) struct Slides {
    dir: Option<PathBuf>,
    clip: Option<ClipId>,
    loading: Option<Receiver<Option<Strip>>>,
    cells: Vec<TextureHandle>,
    /// The cells' width over their height.
    aspect: f32,
    /// The input time the first cell showed at.
    since: f64,
}

impl Slides {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir, ..Self::default() }
    }

    /// Paints the cell that is due into `frame`; the moment of `clip` it stands for, or `None`
    /// while there is no strip (yet).
    pub fn paint(&mut self, ui: &Ui, clip: &ClipEntry, frame: Rect) -> Option<TimeSpan> {
        if self.clip != Some(clip.id) {
            self.release();
            self.clip = Some(clip.id);
            self.loading = self.dir.clone().and_then(|dir| load(dir, clip, ui.ctx().clone()));
        }
        let now = ui.input(|input| input.time);
        match self.loading.as_ref().map(Receiver::try_recv) {
            Some(Ok(Some(strip))) => {
                self.loading = None;
                self.since = now;
                self.show(ui.ctx(), clip.id, &strip);
            }
            Some(Ok(None) | Err(TryRecvError::Disconnected)) => self.loading = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        let passed = (now - self.since).max(0.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a count of cells shown since the pointer rested, never negative"
        )]
        let index = (passed / DWELL) as usize % self.cells.len().max(1);
        let cell = self.cells.get(index)?;
        ui.ctx().request_repaint_after(Duration::from_secs_f64(DWELL - passed % DWELL));
        let uv = cover_uv(frame.width() / frame.height().max(1.0), self.aspect);
        ui.painter().with_clip_rect(frame).image(cell.id(), frame, uv, Color32::WHITE);
        let (index, count) = (i64::try_from(index).ok()?, i64::try_from(self.cells.len()).ok()?);
        let duration = clip.sidecar.duration.as_hns();
        Some(TimeSpan::from_hns(duration.saturating_mul(2 * index + 1) / (2 * count)))
    }

    /// The pointer left the tile: the cells go.
    pub fn release(&mut self) {
        self.clip = None;
        self.loading = None;
        self.cells.clear();
    }

    fn show(&mut self, ctx: &Context, clip: ClipId, strip: &Strip) {
        let size = |value: u32| usize::try_from(value).unwrap_or(0);
        let (width, height, count) =
            (size(strip.cell_width), size(strip.height), size(strip.cells));
        let row = width * 4;
        if row == 0 || height == 0 || strip.pixels.len() != row * count * height {
            return;
        }
        #[expect(clippy::cast_precision_loss, reason = "cell sizes are far below 2^24")]
        let aspect = width as f32 / height as f32;
        self.aspect = aspect;
        self.cells = (0..count)
            .map(|cell| {
                let mut pixels = Vec::with_capacity(row * height);
                for line in strip.pixels.chunks_exact(row * count) {
                    pixels.extend_from_slice(&line[cell * row..(cell + 1) * row]);
                }
                let image = egui::ColorImage::from_rgba_unmultiplied([width, height], &pixels);
                ctx.load_texture(
                    format!("hover strip {clip} cell {cell}"),
                    image,
                    TextureOptions::LINEAR,
                )
            })
            .collect();
    }
}

/// Reads the kept strip of `clip` in `dir` on a thread of its own; `None` when the thread did
/// not start.
fn load(dir: PathBuf, clip: &ClipEntry, ctx: Context) -> Option<Receiver<Option<Strip>>> {
    let (send, receive) = mpsc::channel();
    let (id, bytes) = (clip.id, clip.size.as_bytes());
    let cells = u32::try_from(strip::KEPT_CELLS).unwrap_or(u32::MAX);
    let read = move || {
        // The pointer has left when nobody listens.
        let _pointer_left = send.send(strip::read(&dir, id, bytes, cells));
        ctx.request_repaint();
    };
    std::thread::Builder::new().name("hover-strip".to_owned()).spawn(read).ok()?;
    Some(receive)
}
