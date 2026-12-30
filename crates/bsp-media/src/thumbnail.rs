//! The recipe of a clip's stills: which frames a thumbnail and a film strip show, and their
//! scaling and conversion to RGBA. The frames come from a decoder the caller makes
//! ([`StillDecoder`]): the graphics card's, through `bsp_decode::stills`. This crate
//! decodes no video, so the choice of the frame and its conversion stay here, in one place, and
//! the decoder stays with the GPU code.
//!
//! - [`thumbnail_with`] decodes the keyframe at or before the requested time, one intra frame,
//!   then converts it. The library's card and the picture stored beside the clip show it
//!   (`bsp_store::library::picture`), so a picture costs one frame, not a GOP of up to a second.
//!   Only when that keyframe lies before the user's in point does it decode on to the
//!   exact frame (at most one GOP).
//! - [`filmstrip_with`] decodes only keyframes, one per strip cell, so a 30 s clip's strip costs
//!   a few intra frames instead of every frame; cells between two keyframes repeat the earlier
//!   one, which is what a timeline at that zoom shows anyway.
//! - Conversion: the frame is box-averaged down in its YUV planes (each output pixel averages its
//!   source box, chroma from the matching chroma box) and only the output pixels are converted to RGB,
//!   with the matrix and range from the sequence header (BT.709 unless it says BT.601 or
//!   BT.2020; limited range unless flagged full). Samples above 8 bits are scaled to 8 bits; a
//!   PQ (HDR) clip is not tone-mapped, so its thumbnail looks flat.
//! - [`box_means`] gives the mean colour of each box of an RGBA picture, for a caller that
//!   shrinks a still further (the editor's ambient fill).
//!
//! The result is our own [`RgbaImage`], not the `image` crate's, so the recorder that links this
//! crate does not pull in an image codec; the app converts it where it saves or uploads one.

use std::path::Path;

use bsp_model::time::TimeSpan;

use crate::codec::{PictureInfo, VideoConfig};
use crate::decode::{Frame, Plane, PlaneRef};
use crate::error::{MediaError, Result};
use crate::read::{Mp4File, Track};

/// An 8-bit RGBA picture, rows top to bottom without padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The decoder of a still's frames, the caller's (module doc). It decodes every sample it is sent,
/// but only the frame of the one sample a still shows leaves it: reading a frame back costs more
/// than its decode, and a still behind an in point sends up to a GOP.
pub trait StillDecoder {
    /// Takes the track's decoder header before the first sample and after a flush.
    fn prime(&mut self, header: &[u8]) -> Result<()>;
    /// Takes one MP4 sample; it may rewrite the sample in place. The frame of the sample sent with
    /// `wanted` comes back when it is out already.
    fn send(&mut self, sample: &mut [u8], pts: i64, wanted: i64) -> Result<Option<Frame>>;
    /// Waits for the frames in flight up to the one of the sample sent with `wanted`; `None` when
    /// it is not among them.
    fn drain(&mut self, wanted: i64) -> Result<Option<Frame>>;
    fn flush(&mut self) -> Result<()>;
}

/// The keyframe at or before the frame presented at `at`, scaled down to at most `max_width`
/// pixels wide, on the decoder `open` makes for the clip's video: one intra frame to decode
/// instead of up to a GOP. When that keyframe is presented before `earliest` (an in point the
/// user set), the frame at `at` itself.
pub fn thumbnail_with<D: StillDecoder>(
    path: &Path,
    at: TimeSpan,
    earliest: TimeSpan,
    max_width: u32,
    open: impl FnOnce(&VideoConfig) -> Result<D>,
) -> Result<RgbaImage> {
    let file = Mp4File::open(path)?;
    let (index, track) = video(&file)?;
    let target = frame_at(track, at)?;
    let key = track.keyframe_at_or_before(target).ok_or(MediaError::Malformed("no keyframe"))?;
    let key_time = track.samples.get(key).map(|s| track.presentation_time(s.pts));
    let shown = if key_time.is_some_and(|time| time >= earliest) { key } else { target };
    let mut decoder = decoder_of(track, open)?;
    let frame = decode_range(&mut decoder, &file, index, key, shown)?;
    let (width, height) = scaled_size(&frame, Fit::Width(max_width));
    Ok(to_rgba(&frame, width, height, info(track)))
}

/// `count` pictures `height` pixels high, spread evenly over the presented duration, on the
/// decoder `open` makes for the clip's video.
pub fn filmstrip_with<D: StillDecoder>(
    path: &Path,
    count: usize,
    height: u32,
    open: impl FnOnce(&VideoConfig) -> Result<D>,
) -> Result<Vec<RgbaImage>> {
    filmstrip_from(&Mp4File::open(path)?, count, height, open)
}

/// [`filmstrip_with`] of a clip that is open already, wherever its bytes come from: it reads
/// the clip's keyframes and nothing between them.
pub fn filmstrip_from<D: StillDecoder>(
    file: &Mp4File,
    count: usize,
    height: u32,
    open: impl FnOnce(&VideoConfig) -> Result<D>,
) -> Result<Vec<RgbaImage>> {
    let (index, track) = video(file)?;
    let mut decoder = decoder_of(track, open)?;
    let duration = track.presented_duration();
    let mut out: Vec<RgbaImage> = Vec::with_capacity(count);
    let mut last: Option<usize> = None;
    let cells = i64::try_from(count).map_err(|_| MediaError::TooLarge("filmstrip"))?;
    for cell in 0..cells {
        let at = TimeSpan::from_hns(duration.as_hns().saturating_mul(2 * cell + 1) / (2 * cells));
        let key = track
            .keyframe_at_or_before(frame_at(track, at)?)
            .ok_or(MediaError::Malformed("no keyframe"))?;
        if last == Some(key)
            && let Some(previous) = out.last()
        {
            out.push(previous.clone());
            continue;
        }
        decoder.flush()?;
        let frame = decode_range(&mut decoder, file, index, key, key)?;
        let (width, height) = scaled_size(&frame, Fit::Height(height));
        out.push(to_rgba(&frame, width, height, info(track)));
        last = Some(key);
    }
    Ok(out)
}

fn video(file: &Mp4File) -> Result<(usize, &Track)> {
    let index = file.video_track().ok_or(MediaError::NoVideo)?;
    Ok((index, file.track(index).ok_or(MediaError::NoVideo)?))
}

/// The decoder `open` makes for the track's video.
fn decoder_of<D>(track: &Track, open: impl FnOnce(&VideoConfig) -> Result<D>) -> Result<D> {
    let spec = track.spec.as_video().ok_or(MediaError::NoVideo)?;
    open(&spec.config)
}

fn info(track: &Track) -> Option<PictureInfo> {
    track.spec.as_video().map(|v| v.config.info())
}

/// The sample presented at `at`, clamped to the presented range.
fn frame_at(track: &Track, at: TimeSpan) -> Result<usize> {
    let (start, end) = track.presented_range();
    let pts = track.media_pts_at(at).clamp(start, (end - 1).max(start));
    track.sample_at(pts).ok_or(MediaError::Malformed("no presented video"))
}

/// Decodes samples `first..=target` (a keyframe first) and returns the frame of `target`.
fn decode_range(
    decoder: &mut impl StillDecoder,
    file: &Mp4File,
    track: usize,
    first: usize,
    target: usize,
) -> Result<Frame> {
    let config = file
        .track(track)
        .and_then(|t| t.spec.as_video())
        .map(|v| v.config.decoder_header())
        .unwrap_or_default();
    decoder.prime(config)?;
    let wanted = i64::try_from(target).map_err(|_| MediaError::TooLarge("sample index"))?;
    let mut buf = Vec::new();
    let mut found = None;
    for index in first..=target {
        file.read_sample(track, index, &mut buf)?;
        let pts = i64::try_from(index).unwrap_or(i64::MAX);
        found = found.or(decoder.send(&mut buf, pts, wanted)?);
    }
    if found.is_none() {
        found = decoder.drain(wanted)?;
    }
    found.ok_or(MediaError::VideoDecoder { stage: "decode to the requested frame", code: 0 })
}

#[derive(Clone, Copy)]
enum Fit {
    Width(u32),
    Height(u32),
}

/// The output size: never larger than the frame, aspect kept, at least 1x1.
fn scaled_size(frame: &Frame, fit: Fit) -> (usize, usize) {
    let (w, h) = (frame.width(), frame.height());
    let (width, height) = match fit {
        Fit::Width(max) => {
            let width = usize::try_from(max).unwrap_or(usize::MAX).clamp(1, w);
            (width, (h * width + w / 2) / w)
        }
        Fit::Height(max) => {
            let height = usize::try_from(max).unwrap_or(usize::MAX).clamp(1, h);
            ((w * height + h / 2) / h, height)
        }
    };
    (width.max(1), height.max(1))
}

/// Box-averages `frame` to `width` x `height` and converts it to RGBA (module doc).
fn to_rgba(frame: &Frame, width: usize, height: usize, info: Option<PictureInfo>) -> RgbaImage {
    let matrix = Matrix::new(info);
    let planes = [frame.plane(Plane::Y), frame.plane(Plane::U), frame.plane(Plane::V)];
    // Each output column's source columns, per plane: the same on every row.
    let boxes = planes.each_ref().map(|plane| {
        plane
            .as_ref()
            .map_or_else(Vec::new, |p| (0..width).map(|x| span(x, width, p.width)).collect())
    });
    let mut sums = Vec::new();
    let mut means: [Vec<f32>; 3] = Default::default();
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for ((plane, boxes), row) in planes.iter().zip(&boxes).zip(&mut means) {
            row.clear();
            match plane {
                Some(plane) => {
                    let rows = span(y, height, plane.height);
                    row_means(plane, rows, boxes, frame.bit_depth(), &mut sums, row);
                }
                None => row.resize(width, 128.0),
            }
        }
        let [luma, cb, cr] = &means;
        for ((&luma, &cb), &cr) in luma.iter().zip(cb).zip(cr) {
            pixels.extend_from_slice(&matrix.rgba(luma, cb, cr));
        }
    }
    RgbaImage {
        width: u32::try_from(width).unwrap_or(u32::MAX),
        height: u32::try_from(height).unwrap_or(u32::MAX),
        pixels,
    }
}

/// Appends to `means` the mean sample value, scaled to 8 bits, of each source box of one output
/// row: source `rows` by the source columns of `boxes`, one box per output pixel. The rows are
/// first summed column by column into `sums`, a pass over whole rows, then each box adds up its
/// few columns. Summing a few samples per box and row, with two divisions per box for its
/// columns, took about 12 ms of a 1440p keyframe's 19 ms picture, twice its decode; now about 4
/// ms of 11 ms. A column sum fits `u32`: AV1 samples have at
/// most 12 bits and a plane at most 65536 rows.
#[expect(
    clippy::cast_precision_loss,
    reason = "box sums of 8- to 12-bit samples; f32 is close enough for a thumbnail"
)]
fn row_means(
    plane: &PlaneRef<'_>,
    rows: (usize, usize),
    boxes: &[(usize, usize)],
    bit_depth: u8,
    sums: &mut Vec<u32>,
    means: &mut Vec<f32>,
) {
    let scale = f32::from(1u16 << u32::from(bit_depth.saturating_sub(8)));
    sums.clear();
    sums.resize(plane.width, 0);
    for row in rows.0..rows.1 {
        let start = row * plane.stride;
        if bit_depth > 8 {
            let Some(samples) = plane.data.get(start..start + plane.width * 2) else { continue };
            for (sum, pair) in sums.iter_mut().zip(samples.as_chunks::<2>().0) {
                *sum += u32::from(u16::from_le_bytes(*pair));
            }
        } else {
            let Some(samples) = plane.data.get(start..start + plane.width) else { continue };
            for (sum, sample) in sums.iter_mut().zip(samples) {
                *sum += u32::from(*sample);
            }
        }
    }
    let height = rows.1 - rows.0;
    means.extend(boxes.iter().map(|&(x0, x1)| {
        let sum: u64 = sums.get(x0..x1).unwrap_or_default().iter().map(|&c| u64::from(c)).sum();
        sum as f32 / ((x1 - x0) * height).max(1) as f32 / scale
    }));
}

/// The mean colour of each box of an RGBA picture cut into `out.0` by `out.1` boxes, row by row:
/// `pixels` are rows of `size.0` pixels, `size.1` of them. A box is at least one pixel; a picture
/// without pixels gives black. The alpha is left out. A box sum fits `u32` up to 16 million pixels
/// a box.
///
/// The loop lives here and not with its caller, the editor's ambient fill
/// (`ui_editor::logic::ambient`): the dev profile optimises this crate for the tests' pixel loops
/// (`Cargo.toml`). In the editor's unoptimised test build it took 17 to 41 ms for the 16 cells of
/// one strip, on the UI thread, about 0.9 s of a walkthrough that opens the Viewer
/// \[measured\].
#[expect(
    clippy::cast_precision_loss,
    reason = "sums and counts of a box's bytes; f32 is close enough for a fill"
)]
pub fn box_means(pixels: &[u8], size: (usize, usize), out: (usize, usize)) -> Vec<[f32; 3]> {
    let mut means = Vec::with_capacity(out.0 * out.1);
    for row in 0..out.1 {
        let (top, bottom) = span(row, out.1, size.1);
        for column in 0..out.0 {
            let (left, right) = span(column, out.0, size.0);
            let (mut sum, mut count) = ([0_u32; 3], 0_u32);
            for y in top..bottom {
                let from = (y * size.0 + left) * 4;
                let line = pixels.get(from..from + (right - left) * 4).unwrap_or(&[]);
                for pixel in line.as_chunks::<4>().0 {
                    for (total, value) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(*value);
                    }
                    count += 1;
                }
            }
            means.push(sum.map(|total| if count == 0 { 0.0 } else { total as f32 / count as f32 }));
        }
    }
    means
}

/// The source range behind output index `i` of `n` over `len` samples, at least one sample wide.
fn span(i: usize, n: usize, len: usize) -> (usize, usize) {
    let start = i * len / n;
    (start, ((i + 1) * len / n).max(start + 1).min(len))
}

/// YUV to RGB for one matrix and range.
struct Matrix {
    kr: f32,
    kb: f32,
    full_range: bool,
}

impl Matrix {
    fn new(info: Option<PictureInfo>) -> Self {
        let matrix = info.and_then(|i| i.color).map_or(1, |c| c.matrix);
        let (kr, kb) = match matrix {
            5 | 6 => (0.299, 0.114),    // BT.601
            9 | 10 => (0.2627, 0.0593), // BT.2020
            _ => (0.2126, 0.0722),      // BT.709
        };
        Self { kr, kb, full_range: info.is_some_and(|i| i.full_range) }
    }

    fn rgba(&self, y: f32, cb: f32, cr: f32) -> [u8; 4] {
        let (y, cb, cr) = if self.full_range {
            (y / 255.0, (cb - 128.0) / 255.0, (cr - 128.0) / 255.0)
        } else {
            ((y - 16.0) / 219.0, (cb - 128.0) / 224.0, (cr - 128.0) / 224.0)
        };
        let r = y + 2.0 * (1.0 - self.kr) * cr;
        let b = y + 2.0 * (1.0 - self.kb) * cb;
        let g = (y - self.kr * r - self.kb * b) / (1.0 - self.kr - self.kb);
        [to_u8(r), to_u8(g), to_u8(b), 255]
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=255 first"
)]
fn to_u8(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plane of `size` samples from `sample`, rows `stride` bytes apart; the padding is 0xFF.
    fn plane_bytes(
        size: (usize, usize),
        stride: usize,
        wide: bool,
        sample: &impl Fn(usize, usize) -> u16,
    ) -> Vec<u8> {
        let bytes = if wide { 2 } else { 1 };
        let mut data = vec![0xFF; stride * (size.1 - 1) + size.0 * bytes];
        for y in 0..size.1 {
            for x in 0..size.0 {
                let at = y * stride + x * bytes;
                if wide {
                    data[at..at + 2].copy_from_slice(&sample(x, y).to_le_bytes());
                } else {
                    data[at] = u8::try_from(sample(x, y)).unwrap();
                }
            }
        }
        data
    }

    /// The mean of the box behind output pixel `at`, sample by sample.
    #[expect(clippy::cast_precision_loss, reason = "the same f32 mean as the code under test")]
    fn box_mean(
        sample: &impl Fn(usize, usize) -> u16,
        at: (usize, usize),
        out: (usize, usize),
        size: (usize, usize),
    ) -> f32 {
        let (x0, x1) = span(at.0, out.0, size.0);
        let (y0, y1) = span(at.1, out.1, size.1);
        let sum: u64 = (y0..y1).flat_map(|y| (x0..x1).map(move |x| u64::from(sample(x, y)))).sum();
        sum as f32 / ((x1 - x0) * (y1 - y0)) as f32
    }

    #[test]
    fn box_means_are_each_boxes_mean_colour_and_no_pixels_give_black() {
        // Four by two pixels: the left half red 200, the right half blue 100, in two boxes.
        let pixels: Vec<u8> = (0..8)
            .flat_map(|i| if i % 4 < 2 { [200, 0, 0, 255] } else { [0, 0, 100, 9] })
            .collect();
        assert_eq!(box_means(&pixels, (4, 2), (2, 1)), [[200.0, 0.0, 0.0], [0.0, 0.0, 100.0]]);
        // One box over all of it, and more boxes than pixels: each still holds a pixel.
        assert_eq!(box_means(&pixels, (4, 2), (1, 1)), [[100.0, 0.0, 50.0]]);
        let wide = box_means(&pixels, (4, 2), (8, 1));
        assert_eq!(wide.len(), 8);
        assert_eq!((wide[0], wide[7]), ([200.0, 0.0, 0.0], [0.0, 0.0, 100.0]));
        assert_eq!(box_means(&[], (0, 0), (2, 1)), [[0.0; 3]; 2]);
    }

    #[test]
    fn row_means_are_each_box_s_mean_at_8_and_12_bits() {
        let size = (37, 23);
        for (bit_depth, stride) in [(8_u8, 40), (12, 80)] {
            let sample =
                |x: usize, y: usize| u16::try_from((x * 111 + y * 37) % (1 << bit_depth)).unwrap();
            let data = plane_bytes(size, stride, bit_depth > 8, &sample);
            let plane = PlaneRef { data: &data, stride, width: size.0, height: size.1 };
            let scale = f32::from(1_u16 << (bit_depth - 8));
            // Uneven boxes, one output row, and one sample per box.
            for out in [(5, 4), (3, 1), size] {
                let boxes: Vec<_> = (0..out.0).map(|x| span(x, out.0, size.0)).collect();
                let (mut sums, mut means) = (Vec::new(), Vec::new());
                for y in 0..out.1 {
                    means.clear();
                    let rows = span(y, out.1, size.1);
                    row_means(&plane, rows, &boxes, bit_depth, &mut sums, &mut means);
                    let expected: Vec<f32> =
                        (0..out.0).map(|x| box_mean(&sample, (x, y), out, size) / scale).collect();
                    assert_eq!(means, expected, "{bit_depth} bits, {out:?}, row {y}");
                }
            }
        }
    }
}
