//! A film: a picture or a video the user lays over a clip, drawn in the size it stands there
//! ([`FilmPass`]). One pass for whoever shows it and for whoever writes it into a new video, so both
//! have the same bytes at the same size.
//!
//! - **In** goes a decoded picture of any kind a player shows ([`PictureLease`]) or a still one with
//!   alpha ([`Still`]). **Out** come premultiplied RGBA pixels: into a texture ([`Sheet`]), which the
//!   interface lays over the game, or into the place of a layer in the composer's buffer
//!   ([`crate::Composer::set_film`]).
//! - **Where it stands** ([`Stands`]) is in pixels of the picture under it and may lie between two of
//!   them. What is written is the even box around it ([`Stands::on`]), since a layer has even sides at
//!   an even pixel; what of the box the film does not cover stays clear. So an odd place moves nothing.
//! - **The filter** is the mean of what a pixel covers. The card's own smoothing reads two texels an
//!   axis at once, so an axis that shrinks to a third takes two reads. Enlarged, it is that smoothing
//!   alone. Luma and chroma are read apart, each as often as its own plane asks for.
//! - **Transparent pixels** are weighted before they are filtered: what a picture has under its clear
//!   parts shows nowhere.
//! - **Corners and edges** take colour and alpha off together, by how much of a pixel they leave.
//! - **The colours** are those of the film's own stream ([`Colour`]), eight or ten bits, in RGB as every
//!   layer is.

use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;

use crate::compose::{Colour, ColourRange};
use crate::error::GpuError;
use crate::platform::buffers::RawBuffer;
use crate::platform::compute::{ComputeShader, ConstantBuffer, LinearSampler, Pass, dispatch};
use crate::platform::{GpuDevice, PictureFormat, PictureLease, Sheet, Still};
use crate::shaders;

/// Threads per group side (`numthreads(8, 8, 1)`).
const GROUP_SIDE: u32 = 8;
/// The words of `Params` in `film.hlsl`.
const WORDS: usize = 24;

/// What a film shows.
#[derive(Clone, Copy)]
pub enum FilmPicture<'a> {
    Video(&'a PictureLease, Colour),
    Still(&'a Still),
}

/// Where a film stands on the picture under it (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stands {
    /// Its left upper corner and its size, in pixels.
    pub corner: [f32; 2],
    pub size: [f32; 2],
    /// The radius of its corners, in pixels; half its shorter side at most counts.
    pub radius: f32,
}

/// The part of a picture a film is drawn into: its first pixel and its size, all even.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilmBox {
    pub origin: [u32; 2],
    pub size: FrameSize,
}

impl Stands {
    /// The even box around the film on a picture of `frame`, whose sides are even; `None` when nothing of
    /// it stands there.
    pub fn on(&self, frame: FrameSize) -> Option<FilmBox> {
        let across = self.along(0, frame.width)?;
        let down = self.along(1, frame.height)?;
        Some(FilmBox { origin: [across.0, down.0], size: FrameSize::new(across.1, down.1) })
    }

    /// The first pixel and the length of the box along one axis.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "clamped to a picture's side first, at most 16384"
    )]
    fn along(&self, axis: usize, side: u32) -> Option<(u32, u32)> {
        let (from, length) = (self.corner[axis], self.size[axis]);
        // Also for a place of no number.
        let is_there = length > 0.0 && from < side as f32 && from + length > 0.0;
        if !is_there {
            return None;
        }
        let first = from.floor().clamp(0.0, side as f32) as u32 / 2 * 2;
        let end = (from + length).ceil().clamp(0.0, side as f32) as u32;
        Some((first, end.next_multiple_of(2).min(side) - first))
    }
}

/// Draws films (module doc).
pub struct FilmPass {
    into_sheet: ComputeShader,
    into_buffer: ComputeShader,
    constants: ConstantBuffer<WORDS>,
    sampler: LinearSampler,
    held: Option<[u32; WORDS]>,
}

impl FilmPass {
    /// # Errors
    ///
    /// The driver refuses a shader or a buffer.
    pub fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        Ok(Self {
            into_sheet: ComputeShader::new(device, shaders::FILM)?,
            into_buffer: ComputeShader::new(device, shaders::FILM_LAYER)?,
            constants: ConstantBuffer::new(device)?,
            sampler: LinearSampler::new(device)?,
            held: None,
        })
    }

    /// Queues `picture` as it stands in `place`, a box of [`Stands::on`], into `sheet`, which has the
    /// box's size.
    ///
    /// # Errors
    ///
    /// The sheet has another size.
    pub fn draw(
        &mut self,
        device: &GpuDevice,
        picture: FilmPicture<'_>,
        (stands, place): (&Stands, FilmBox),
        sheet: &Sheet,
    ) -> Result<(), GpuError> {
        if sheet.size() != place.size {
            return Err(GpuError::SizeMismatch { expected: place.size, actual: sheet.size() });
        }
        let _held = device.hold();
        self.tell(device, constants(picture, (stands, place), 0));
        let pass = Pass {
            shader: &self.into_sheet,
            constants: &self.constants,
            sampler: Some(&self.sampler),
            sources: views(&picture),
            targets: sheet.uav_slot(),
        };
        dispatch(device, &pass, groups(place));
        Ok(())
    }

    /// The same into the words of `buffer` from byte `at` on, rows without padding.
    pub(crate) fn draw_layer(
        &mut self,
        device: &GpuDevice,
        picture: FilmPicture<'_>,
        (stands, place): (&Stands, FilmBox),
        (buffer, at): (&RawBuffer, u32),
    ) -> Result<(), GpuError> {
        let targets = buffer.uav_slot().ok_or(GpuError::Unsupported("a buffer to draw into"))?;
        let _held = device.hold();
        self.tell(device, constants(picture, (stands, place), at));
        let pass = Pass {
            shader: &self.into_buffer,
            constants: &self.constants,
            sampler: Some(&self.sampler),
            sources: views(&picture),
            targets,
        };
        dispatch(device, &pass, groups(place));
        Ok(())
    }

    fn tell(&mut self, device: &GpuDevice, words: [u32; WORDS]) {
        if self.held != Some(words) {
            self.constants.update(device, &words);
            self.held = Some(words);
        }
    }
}

fn groups(place: FilmBox) -> [u32; 2] {
    [place.size.width, place.size.height].map(|side| side.div_ceil(GROUP_SIDE))
}

fn views<'a>(picture: &FilmPicture<'a>) -> &'a [Option<ID3D11ShaderResourceView>; 2] {
    match picture {
        FilmPicture::Video(lease, _) => lease.views(),
        FilmPicture::Still(still) => still.views(),
    }
}

/// How often an axis is read whose `from` texels stand on `to` pixels (module doc, The filter).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a side has at most 16384 texels"
)]
fn taps(from: u32, to: f32) -> u32 {
    (from as f32 / (2.0 * to.max(1.0))).ceil().max(1.0) as u32
}

/// The words of `Params`, in its order.
#[expect(clippy::cast_precision_loss, reason = "a side has at most 16384 pixels")]
fn constants(
    picture: FilmPicture<'_>,
    (stands, place): (&Stands, FilmBox),
    at: u32,
) -> [u32; WORDS] {
    let (kind, code, shown, stored, colour) = match picture {
        FilmPicture::Still(still) => (3, 1.0, still.size(), still.size(), Colour::RECORDED),
        FilmPicture::Video(lease, colour) => {
            let (kind, code) = match lease.format() {
                PictureFormat::Nv12 => (0, 255.0),
                // The ten bits stand in the upper ones of sixteen.
                PictureFormat::P010 => (0, 65_535.0 / 64.0),
                PictureFormat::Ayuv => (1, 255.0),
                PictureFormat::Y410 => (2, 1023.0),
            };
            (kind, code, lease.shown(), lease.stored(), colour)
        }
    };
    let depth = if code > 256.0 { 4.0 } else { 1.0 };
    let range = match colour.range {
        ColourRange::Limited => [16.0, 219.0, 128.0, 224.0].map(|limit: f32| limit * depth),
        ColourRange::Full => [0.0, 256.0 * depth - 1.0, 128.0 * depth, 256.0 * depth - 1.0],
    };
    let [kr, kb] = colour.weights;
    let (red, blue) = (2.0 * (1.0 - kr), 2.0 * (1.0 - kb));
    let green = 1.0 - kr - kb;
    let weights = [red, kb * blue / green, kr * red / green, blue];
    let [across, down] = stands.size;
    let corner = [0, 1].map(|axis| stands.corner[axis] - place.origin[axis] as f32);
    let part = [
        shown.width as f32 / stored.width.max(1) as f32,
        shown.height as f32 / stored.height.max(1) as f32,
    ];
    let radius = stands.radius.clamp(0.0, across.min(down) / 2.0);
    let taps = |width, height| [taps(width, across), taps(height, down)];
    let luma = taps(shown.width, shown.height);
    let chroma = taps(shown.width.div_ceil(2), shown.height.div_ceil(2));
    let mut words = [0; WORDS];
    let floats = |values: [f32; 4]| values.map(f32::to_bits);
    let rows = [
        [place.size.width, place.size.height, at, kind],
        floats([corner[0], corner[1], across, down]),
        floats([part[0], part[1], radius, code]),
        floats(range),
        floats(weights),
        [luma[0], luma[1], chroma[0], chroma[1]],
    ];
    for (words, row) in words.as_chunks_mut::<4>().0.iter_mut().zip(rows) {
        *words = row;
    }
    words
}

#[cfg(test)]
#[path = "film_measure_tests.rs"]
mod measure_tests;
#[cfg(test)]
#[path = "film_tests.rs"]
mod tests;
