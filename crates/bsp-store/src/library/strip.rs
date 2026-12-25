//! The kept strip: a clip's timeline strip as one JPEG that stays on this PC when the clip's
//! video leaves it for a copy, so the editor's timeline and the library's hover preview show
//! the clip at once and without the network.
//!
//! - **What it is.** The strip's cells side by side in one picture: [`KEPT_CELLS`] keyframes
//!   spread over the clip, [`KEPT_HEIGHT`] pixels high. One baseline JPEG through the Windows
//!   Imaging Component, as a clip's picture (`super::picture`).
//! - **Where.** `AppPaths::kept_strips_dir`, named by the clip's id and its video's bytes
//!   ([`kept_path`]): a strip of another video of the same clip is never read. The folder is no
//!   cache; nothing evicts a strip, because the video it was made from is not here to make it
//!   again.
//! - **Size ([`KEPT_BUDGET`], our own).** A strip over the budget is written at half the size
//!   in both directions; one that is still over is not kept.
//! - **Who writes it.** The add-on that takes the video off this PC, before it does; the editor
//!   for a clip that was only on a copy already, from the copy's keyframes.
//! - **Untrusted.** [`read`] refuses a picture whose width is no multiple of the cells.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bsp_model::ids::ClipId;

use crate::{atomic, platform};

/// The cells of a kept strip (module doc; the editor's timeline shows as many).
pub const KEPT_CELLS: usize = 16;
/// The height of a kept strip's cells in pixels (module doc; the editor's preview popup at 1.5
/// pixels per point).
pub const KEPT_HEIGHT: u32 = 216;
/// The most bytes of a kept strip (module doc, Size; our own).
pub const KEPT_BUDGET: usize = 512 << 10;
/// The JPEG quality of a kept strip, 0 to 1 (WIC's `ImageQuality`; as a clip's picture).
const QUALITY: f32 = 0.7;

/// A strip's cells side by side: 8-bit RGBA, rows top to bottom, `cell_width * cells` wide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strip {
    pub cell_width: u32,
    pub height: u32,
    pub cells: u32,
    pub pixels: Vec<u8>,
}

impl Strip {
    /// `cells` of `cell_width` by `height` pixels joined row by row; `None` when a cell has
    /// another size or there is none.
    pub fn join(cell_width: u32, height: u32, cells: &[&[u8]]) -> Option<Self> {
        let row = usize::try_from(cell_width).ok()?.checked_mul(4)?;
        let rows = usize::try_from(height).ok()?;
        let same = cells.iter().all(|cell| cell.len() == row * rows);
        if !same || cells.is_empty() || row == 0 || rows == 0 {
            return None;
        }
        let mut pixels = Vec::with_capacity(row * rows * cells.len());
        for y in 0..rows {
            for cell in cells {
                pixels.extend_from_slice(cell.get(y * row..(y + 1) * row)?);
            }
        }
        Some(Self { cell_width, height, cells: u32::try_from(cells.len()).ok()?, pixels })
    }

    /// Every second pixel of every second row (module doc, Size).
    fn halved(&self) -> Option<Self> {
        let (cell_width, height) = (self.cell_width / 2, self.height / 2);
        let cell = usize::try_from(self.cell_width).ok()? * 4;
        let wide = cell * usize::try_from(self.cells).ok()?;
        let (kept_width, kept_rows) =
            (usize::try_from(cell_width).ok()?, usize::try_from(height).ok()?);
        if kept_width == 0 || kept_rows == 0 {
            return None;
        }
        let mut pixels = Vec::with_capacity(self.pixels.len() / 4);
        for row in self.pixels.chunks_exact(wide).step_by(2).take(kept_rows) {
            for cell in row.chunks_exact(cell) {
                let kept = cell.as_chunks::<4>().0.iter().step_by(2).take(kept_width);
                pixels.extend(kept.flatten());
            }
        }
        Some(Self { cell_width, height, cells: self.cells, pixels })
    }

    /// The strip as one JPEG.
    pub fn to_jpeg(&self) -> io::Result<Vec<u8>> {
        platform::encode_jpeg(self.cell_width * self.cells, self.height, &self.pixels, QUALITY)
    }
}

/// Where the kept strip of `clip`, whose video has `video_bytes` bytes, lies in `dir`.
pub fn kept_path(dir: &Path, clip: ClipId, video_bytes: u64) -> PathBuf {
    dir.join(format!("{clip}-{video_bytes}.jpg"))
}

/// Keeps `strip` for `clip` in `dir`, atomically, within the budget (module doc, Size); the
/// bytes it wrote.
pub fn write(dir: &Path, clip: ClipId, video_bytes: u64, strip: &Strip) -> io::Result<usize> {
    let mut jpeg = strip.to_jpeg()?;
    if jpeg.len() > KEPT_BUDGET {
        let small = strip.halved().ok_or_else(|| io::Error::other("the strip is too small"))?;
        jpeg = small.to_jpeg()?;
    }
    if jpeg.len() > KEPT_BUDGET {
        return Err(io::Error::other("the strip is over its budget"));
    }
    atomic::write(&kept_path(dir, clip, video_bytes), &jpeg)?;
    Ok(jpeg.len())
}

/// The kept strip of `clip` in `dir` as `cells` cells; `None` when there is none or it is not
/// one (module doc, Untrusted).
pub fn read(dir: &Path, clip: ClipId, video_bytes: u64, cells: u32) -> Option<Strip> {
    let jpeg = fs::read(kept_path(dir, clip, video_bytes)).ok()?;
    let platform::Rgba { width, height, pixels } = platform::decode_jpeg(&jpeg, u32::MAX).ok()?;
    let fits = cells > 0 && width > 0 && height > 0 && width % cells == 0;
    fits.then(|| Strip { cell_width: width / cells, height, cells, pixels })
}

#[cfg(test)]
#[path = "strip_tests.rs"]
mod tests;
