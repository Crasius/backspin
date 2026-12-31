//! One picture of a new video out of a decoded one, in one compute pass on the card: what an add-on
//! draws over it, the new size, black beside it and the fade at the end. Nothing leaves the card.
//!
//! - **In** goes a decoded picture on the card ([`PictureLease`], NV12 or AYUV) or none, which is
//!   black (a cover is a layer over it). **Out** comes an [`OutputTexture`] in NV12, the encoder's
//!   input. A 4:4:4 picture becomes 4:2:0 as the recorder's own conversion makes it: a chroma sample
//!   is the mean of its 2x2 block, rounded to the nearest code.
//! - **BT.709 in the limited range out**, which is what the recorder's encoders name in their streams,
//!   whatever the clip had ([`Colour`]): the codes of another range or matrix become those as they are
//!   read, each to the nearest one.
//! - **Exact without a layer.** The codes are read, weighted and written as whole numbers, so a
//!   limited picture that is only passed on keeps every byte, and a scaled one has the bytes its
//!   weights say.
//! - **A layer** is premultiplied RGBA of an even size at an even pixel of the picture. A covered
//!   pixel goes over the luma; each two by two block over the one chroma sample under it, with the
//!   block's mean colour and alpha. A pixel the layer leaves clear changes nothing. The colour goes
//!   through the BT.709 matrix the recorder's conversion writes. Layers lie in one buffer on the
//!   card, and only a layer that changed is sent again ([`Composer::set_layer`]).
//! - **A film** ([`Composer::set_film`]) is a layer the card draws itself, into the same buffer: its
//!   place there is made once, and a new picture of it sends nothing.
//! - **Order.** The layers stand on the picture at its own size and are scaled with it, so they are
//!   where the editor shows them at any size.
//! - **A second pass where layers are scaled.** The first puts them on the picture at its own size, in
//!   the part they cover ([`Halfway`]), and the filter reads that part from there: asked at each step of
//!   the filter, two layers took two thirds of the pass on a slow card \[measured\]. The bytes are the
//!   same. The picture between the two is made with the first layer and stays as long as the composer.
//! - **The filter** is `axis`: per axis whole weights that sum to 256.
//! - **The fade** goes through a table of the 256 codes, made with the frame's share.

mod axis;
#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod measure_tests;

use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;

use crate::error::GpuError;
use crate::film::{FilmPass, FilmPicture, Stands};
use crate::platform::buffers::RawBuffer;
use crate::platform::compute::{ComputeShader, ConstantBuffer, Pass, dispatch};
use crate::platform::texture::Halfway;
use crate::platform::{GpuDevice, OutputFormat, OutputTexture, PictureFormat, PictureLease};
use crate::shaders;
use axis::Axis;

/// Layers over one picture at most (`MAX_LAYERS` in the shader; as `bsp_draw::reel` reads).
pub const MAX_LAYERS: usize = 256;

// Word offsets of the `Params` constant buffer in `compose.hlsl`.
const SOURCE_KIND: usize = 6;
const LAYER_COUNT: usize = 7;
const TAPS: usize = 8;
const AXIS_AT: usize = 12;
const IS_FADED: usize = 16;
const IS_FULL: usize = 17;
const LUMA_MOVES: usize = 18;
const LAID: usize = 20;
const CHROMA_TURNS: usize = 24;
const LAYERS: usize = 28;
const LAYER_WORDS: usize = 8;
const FADE: usize = LAYERS + LAYER_WORDS * MAX_LAYERS;
const WORDS: usize = FADE + 128;

/// Threads per group side (`numthreads(8, 8, 1)`); each thread writes a 2x2 block.
const GROUP_SIDE: u32 = 8;

/// How eight-bit colour maps to a stream's codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourRange {
    /// Luma 16 to 235, chroma 16 to 240: every clip the recorder made.
    Limited,
    Full,
}

/// The weights of red and blue in BT.709's luma.
const BT709: [f32; 2] = [0.2126, 0.0722];

/// How the codes of a stream mean its colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    pub range: ColourRange,
    /// The weights of red and blue in the luma of its matrix.
    pub weights: [f32; 2],
}

impl Colour {
    /// Every clip the recorder made, and every video that is made here.
    pub const RECORDED: Self = Self { range: ColourRange::Limited, weights: BT709 };

    /// What makes BT.709's codes of this matrix's, in the limited range and from grey: what a step of Cb
    /// and one of Cr add to the luma, both zero for BT.709 alone, and BT.709's Cb and Cr as shares of
    /// both.
    fn into_bt709(self) -> ([f32; 2], [f32; 4]) {
        if self.weights.map(f32::to_bits) == BT709.map(f32::to_bits) {
            return ([0.0; 2], [1.0, 0.0, 0.0, 1.0]);
        }
        let ([kr, kb], [red_share, blue_share]) = (self.weights, BT709);
        // Red, green and blue less the luma, for a whole Cb and for a whole Cr.
        let (red, blue) = ([0.0, 2.0 * (1.0 - kr)], [2.0 * (1.0 - kb), 0.0]);
        let green = [0, 1].map(|of| -(kr * red[of] + kb * blue[of]) / (1.0 - kr - kb));
        let luma = [0, 1].map(|of| {
            let green_share = 1.0 - red_share - blue_share;
            red_share * red[of] + green_share * green[of] + blue_share * blue[of]
        });
        let cb = [0, 1].map(|of| (blue[of] - luma[of]) / (2.0 * (1.0 - blue_share)));
        let cr = [0, 1].map(|of| (red[of] - luma[of]) / (2.0 * (1.0 - red_share)));
        // 219 steps of luma and 224 of chroma.
        (luma.map(|share| share * 219.0 / 224.0), [cb[0], cb[1], cr[0], cr[1]])
    }
}

/// What a composer makes of its pictures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Composition {
    /// The size of the pictures that come in, both sides even.
    pub from: FrameSize,
    /// The new video's size.
    pub to: FrameSize,
    /// Where the picture stands in it and how large, all even; the rest is black.
    pub origin: [u32; 2],
    pub size: FrameSize,
    /// What the codes that come in mean.
    pub colour: Colour,
}

impl Composition {
    /// The whole picture as the whole video.
    pub const fn whole(from: FrameSize, to: FrameSize, colour: Colour) -> Self {
        Self { from, to, origin: [0; 2], size: to, colour }
    }

    fn check(&self) -> Result<(), GpuError> {
        let fits = |axis: usize, size: u32, whole: u32| {
            self.origin[axis].is_multiple_of(2) && self.origin[axis] + size <= whole
        };
        let is_even = self.from.is_even() && self.to.is_even() && self.size.is_even();
        if is_even
            && fits(0, self.size.width, self.to.width)
            && fits(1, self.size.height, self.to.height)
        {
            Ok(())
        } else {
            Err(GpuError::InvalidSize { size: self.size, why: "it needs even sides inside" })
        }
    }
}

/// A layer's picture (module doc, A layer).
#[derive(Clone, Copy, Debug)]
pub struct Layer<'a> {
    pub origin: [u32; 2],
    pub size: [u32; 2],
    /// Premultiplied red, green, blue and alpha, rows from the top.
    pub pixels: &'a [u8],
}

/// A layer's place in the buffer.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    at: u32,
    room: u32,
}

/// The pass that puts the layers on, and where it leaves the picture (module doc).
struct Laid {
    shader: ComputeShader,
    picture: Halfway,
}

/// Makes the pictures of one new video (module doc).
pub struct Composer {
    composition: Composition,
    shader: ComputeShader,
    constants: ConstantBuffer<WORDS>,
    words: Box<[u32; WORDS]>,
    /// The words changed since the constant buffer was written.
    is_stale: bool,
    axes: RawBuffer,
    pixels: RawBuffer,
    places: Vec<Place>,
    /// Draws the layers that are films; none until the first.
    films: Option<FilmPass>,
    laid: Option<Laid>,
}

impl Composer {
    pub fn new(device: &GpuDevice, composition: Composition) -> Result<Self, GpuError> {
        composition.check()?;
        let shader = ComputeShader::new(device, shaders::COMPOSE)?;
        let mut words = Box::new([0; WORDS]);
        let Composition { from, to, origin, size, colour } = composition;
        let place = [to.width, to.height, origin[0], origin[1], size.width, size.height];
        put(&mut words, 0, &place);
        put(&mut words, IS_FULL, &[u32::from(colour.range == ColourRange::Full)]);
        let (moves, turns) = colour.into_bt709();
        put(&mut words, LUMA_MOVES, &moves.map(f32::to_bits));
        put(&mut words, CHROMA_TURNS, &turns.map(f32::to_bits));
        let axes = axes(device, from, size, &mut words)?;
        Ok(Self {
            composition,
            shader,
            constants: ConstantBuffer::new(device)?,
            words,
            is_stale: true,
            axes,
            pixels: RawBuffer::new(device, 0)?,
            places: Vec::new(),
            films: None,
            laid: None,
        })
    }

    pub fn composition(&self) -> &Composition {
        &self.composition
    }

    /// Puts `layer` on the pictures from the next one on, over the layers before `index` and under
    /// those after it; `None` takes it off. A layer that stays as it is needs no call.
    pub fn set_layer(
        &mut self,
        device: &GpuDevice,
        index: usize,
        layer: Option<Layer<'_>>,
    ) -> Result<(), GpuError> {
        self.know(index)?;
        let mut entry = [0; 5];
        if let Some(layer) = layer {
            let [width, height] = layer.size;
            let bytes = usize::try_from(u64::from(width) * u64::from(height) * 4).ok();
            let is_whole = bytes == Some(layer.pixels.len());
            let is_even = layer.origin.iter().chain(&layer.size).all(|side| side.is_multiple_of(2));
            if !is_whole || !is_even {
                return Err(GpuError::Unsupported("a layer that is not whole or not even"));
            }
            let at = self.room(device, index, layer.pixels.len())?;
            self.pixels.write(device, at, layer.pixels);
            entry = [layer.origin[0], layer.origin[1], width, height, at];
        }
        self.set(LAYERS + index * LAYER_WORDS, &entry);
        Ok(())
    }

    /// Draws `picture` as layer `index`, where it `stands` on the pictures at their own size, from the
    /// next one on; `None` takes it off, and so does a place beside them. One that shows the same picture
    /// in the same place needs no call.
    pub fn set_film(
        &mut self,
        device: &GpuDevice,
        index: usize,
        film: Option<(FilmPicture<'_>, &Stands)>,
    ) -> Result<(), GpuError> {
        self.know(index)?;
        let place = film.and_then(|(_, stands)| stands.on(self.composition.from));
        let Some(((picture, stands), place)) = film.zip(place) else {
            self.set(LAYERS + index * LAYER_WORDS, &[0; 5]);
            return Ok(());
        };
        let mut films = match self.films.take() {
            Some(films) => films,
            None => FilmPass::new(device)?,
        };
        let FrameSize { width, height } = place.size;
        // At most 16384 pixels a side, four bytes each.
        let bytes = usize::try_from(u64::from(width) * u64::from(height) * 4).unwrap_or(usize::MAX);
        let at = self.room(device, index, bytes)?;
        if self.pixels.uav_slot().is_none() {
            let own = RawBuffer::to_draw_into(device, self.pixels.bytes())?;
            own.copy(device, 0, (&self.pixels, 0, self.pixels.bytes()));
            self.pixels = own;
        }
        let drawn = films.draw_layer(device, picture, (stands, place), (&self.pixels, at));
        self.films = Some(films);
        drawn?;
        let [left, top] = place.origin;
        self.set(LAYERS + index * LAYER_WORDS, &[left, top, width, height, at]);
        Ok(())
    }

    /// Has a place for layer `index`, and for those before it.
    fn know(&mut self, index: usize) -> Result<(), GpuError> {
        if index >= MAX_LAYERS {
            return Err(GpuError::Unsupported("more layers than a pass takes"));
        }
        if self.places.len() <= index {
            self.places.resize(index + 1, Place::default());
            self.set(LAYER_COUNT, &[u32::try_from(index + 1).unwrap_or(0)]);
        }
        Ok(())
    }

    /// Where layer `index` finds room for `bytes`. A layer that outgrows its room moves the buffer
    /// into a larger one, the other layers with it, on the card.
    fn room(&mut self, device: &GpuDevice, index: usize, bytes: usize) -> Result<u32, GpuError> {
        let too_large = GpuError::Unsupported("layers of more than 4 GB");
        let Ok(bytes) = u32::try_from(bytes) else { return Err(too_large) };
        if let Some(place) = self.places.get(index).filter(|place| place.room >= bytes) {
            return Ok(place.at);
        }
        let mut places = self.places.clone();
        if let Some(place) = places.get_mut(index) {
            place.room = bytes;
        }
        let mut at = 0_u32;
        for place in &mut places {
            place.at = at;
            at = at.checked_add(place.room).ok_or(GpuError::Unsupported("layers of 4 GB"))?;
        }
        if at > self.pixels.bytes() {
            let larger = if self.pixels.uav_slot().is_some() {
                RawBuffer::to_draw_into(device, at)?
            } else {
                RawBuffer::new(device, at)?
            };
            for (new, old) in places.iter().zip(&self.places) {
                larger.copy(device, new.at, (&self.pixels, old.at, old.room));
            }
            self.pixels = larger;
        }
        for (index, place) in places.iter().enumerate() {
            self.set(LAYERS + index * LAYER_WORDS + 4, &[place.at]);
        }
        let own = places.get(index).map_or(0, |place| place.at);
        self.places = places;
        Ok(own)
    }

    /// Queues the picture of `source`, black without one, into `target`, with the layers that are
    /// set. `kept` is the share of it that stands over black, for the end of a video that goes out.
    /// Nothing waits: whoever reads `target` on this device comes after the pass.
    pub fn compose(
        &mut self,
        device: &GpuDevice,
        source: Option<&PictureLease>,
        kept: Option<f32>,
        target: &OutputTexture,
    ) -> Result<(), GpuError> {
        let Composition { from, to, size, .. } = self.composition;
        if target.format() != OutputFormat::Nv12 {
            return Err(GpuError::Unsupported("another output than NV12"));
        }
        if target.size() != to {
            return Err(GpuError::SizeMismatch { expected: to, actual: target.size() });
        }
        let kind = match source {
            None => 0,
            Some(picture) if picture.shown() != from => {
                return Err(GpuError::SizeMismatch { expected: from, actual: picture.shown() });
            }
            Some(picture) => match picture.format() {
                PictureFormat::Nv12 => 1,
                PictureFormat::Ayuv => 2,
                PictureFormat::P010 | PictureFormat::Y410 => {
                    return Err(GpuError::Unsupported("a picture of more than 8 bits"));
                }
            },
        };
        self.set(SOURCE_KIND, &[kind]);
        self.set(IS_FADED, &[u32::from(kept.is_some())]);
        if let Some(kept) = kept {
            self.set(FADE, &fade(kept));
        }
        let part = if from == size { None } else { self.covered() };
        self.set(LAID, &part.unwrap_or_default());
        if std::mem::take(&mut self.is_stale) {
            self.constants.update(device, &self.words);
        }
        let [luma, chroma] = source.map_or([None, None], |picture| picture.views().clone());
        let (pixels, axes) = (self.pixels.view().clone(), self.axes.view().clone());
        let mut sources = [luma, chroma, Some(pixels), Some(axes), None, None];
        if let Some([.., width, height]) = part {
            let views = self.lay(device, &sources, [width, height])?;
            sources[4..].clone_from_slice(&views);
        }
        let pass = Pass {
            shader: &self.shader,
            constants: &self.constants,
            sampler: None,
            sources: &sources,
            targets: target.uav_slots(),
        };
        let groups = [(to.width / 2).div_ceil(GROUP_SIDE), (to.height / 2).div_ceil(GROUP_SIDE)];
        dispatch(device, &pass, groups);
        Ok(())
    }

    /// The part of the picture that layers cover, its first pixel and its size; `None` without a layer.
    fn covered(&self) -> Option<[u32; 4]> {
        let FrameSize { width, height } = self.composition.from;
        let mut part = None::<[u32; 4]>;
        let entries = self.words.get(LAYERS..FADE)?.as_chunks::<LAYER_WORDS>().0;
        for &[x, y, across, down, ..] in entries.iter().take(self.places.len()) {
            let end = [x.saturating_add(across).min(width), y.saturating_add(down).min(height)];
            if x < end[0] && y < end[1] {
                let [left, top, right, bottom] = part.unwrap_or([x, y, end[0], end[1]]);
                part = Some([left.min(x), top.min(y), right.max(end[0]), bottom.max(end[1])]);
            }
        }
        part.map(|[left, top, right, bottom]| [left, top, right - left, bottom - top])
    }

    /// Queues the pass that puts the layers on the part of the picture of `size` the constants name; the
    /// views of what it leaves.
    fn lay(
        &mut self,
        device: &GpuDevice,
        sources: &[Option<ID3D11ShaderResourceView>],
        size: [u32; 2],
    ) -> Result<[Option<ID3D11ShaderResourceView>; 2], GpuError> {
        let laid = match &mut self.laid {
            Some(laid) => laid,
            none => none.insert(Laid {
                shader: ComputeShader::new(device, shaders::LAY)?,
                picture: Halfway::new(device, self.composition.from)?,
            }),
        };
        let pass = Pass {
            shader: &laid.shader,
            constants: &self.constants,
            sampler: None,
            sources,
            targets: laid.picture.uavs(),
        };
        dispatch(device, &pass, size.map(|side| (side / 2).div_ceil(GROUP_SIDE)));
        Ok(laid.picture.views().clone())
    }

    /// Writes `values` into the constants from word `at` on, when they differ.
    fn set(&mut self, at: usize, values: &[u32]) {
        if self.words.get(at..at + values.len()) != Some(values) {
            put(&mut self.words, at, values);
            self.is_stale = true;
        }
    }
}

fn put(words: &mut [u32; WORDS], at: usize, values: &[u32]) {
    if let Some(words) = words.get_mut(at..at + values.len()) {
        words.copy_from_slice(values);
    }
}

/// The four axes from pictures of `from` to `to` in one buffer, their taps and places in `words`;
/// taps of 0 when nothing is scaled.
fn axes(
    device: &GpuDevice,
    from: FrameSize,
    to: FrameSize,
    words: &mut [u32; WORDS],
) -> Result<RawBuffer, GpuError> {
    let mut bytes = Vec::new();
    if from != to {
        let side = |side: u32| usize::try_from(side).unwrap_or(0);
        let sides = [(from.width, to.width), (from.height, to.height)]
            .map(|(from, to)| (side(from), side(to)));
        let [across, down] = sides;
        let half = |(from, to): (usize, usize)| (from / 2, to / 2);
        for (at, (from, to)) in [across, down, half(across), half(down)].into_iter().enumerate() {
            let axis = Axis::new(from, to);
            put(words, TAPS + at, &[u32::try_from(axis.taps()).unwrap_or(0)]);
            put(words, AXIS_AT + at, &[u32::try_from(bytes.len()).unwrap_or(0)]);
            axis.words(&mut bytes);
        }
    }
    let buffer = RawBuffer::new(device, u32::try_from(bytes.len()).unwrap_or(0))?;
    buffer.write(device, 0, &bytes);
    Ok(buffer)
}

/// The codes of luma and chroma after the fade that keeps the share `kept`, four to a word.
fn fade(kept: f32) -> [u32; 128] {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded and clamped to 0..=255 before the cast"
    )]
    let code = |value: u8, to: f32| {
        (f32::from(value) - to).mul_add(kept, to).round().clamp(0.0, 255.0) as u8
    };
    let mut words = [0; 128];
    let codes = (0..=u8::MAX).map(|value| code(value, 16.0));
    let codes = codes.chain((0..=u8::MAX).map(|value| code(value, 128.0)));
    for (at, code) in codes.enumerate() {
        words[at / 4] |= u32::from(code) << (at % 4 * 8);
    }
    words
}
