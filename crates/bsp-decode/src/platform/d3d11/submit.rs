//! One picture handed to the driver: what it is told, in which order, and what happens when it has no
//! room.
//!
//! - **The order**: one `DecoderBeginFrame`, its buffers filled and given back, one
//!   `SubmitDecoderBuffers` with all of them, one `DecoderEndFrame`. Nothing waits for the card and
//!   nothing is flushed: a later read of the slot is ordered behind the decode by the context.
//! - **One hold.** The context is one for the whole process, and a call of another thread between the
//!   begin and the end is not allowed. So it is held from the begin that succeeded to the end, and on
//!   until the caller has queued its copy of the picture.
//! - **No room yet** ([`is_busy`]): the driver takes no further picture until it is done with some it
//!   has. The first wait is one for the card to get past what is queued. A driver that has no room then
//!   either waits for the card's video decoder, which tells nobody: it is asked again after a rest each.
//!   No wait holds anything, or the window's drawing would stand still with it. They end at
//!   [`PATIENCE`].
//! - **Few under way** ([`under_way`]). The driver keeps a buffer for each picture the card has not
//!   decoded yet, as large as the largest one could be: 5.7 MB in 1440p. On the way to a frame late in
//!   its group a hundred pictures are handed over at once, which took 190 MB and brought the frame no
//!   earlier. So a picture waits, before the hold, until the card is near.
//! - **A buffer that was not given back** is not the driver's to read: the picture fails before it is
//!   submitted.
#![expect(unsafe_code, reason = "the driver's buffers")]

use bsp_model::time::{Clock, TimeSpan};
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_VIDEO_DECODER_BUFFER_BITSTREAM, D3D11_VIDEO_DECODER_BUFFER_DESC,
    D3D11_VIDEO_DECODER_BUFFER_INVERSE_QUANTIZATION_MATRIX,
    D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS, D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL,
    D3D11_VIDEO_DECODER_BUFFER_TYPE,
};
use windows::core::HRESULT;

use super::device::{empty, failed};
use super::dxva::{Av1Tile, Plain, ShortSlice, bytes};
use crate::error::DecodeError;
use crate::stream::{Matrices, Parameters, Picture};

/// `winerror.h` and `d3d9.h`; the `windows` crate holds neither. `DecoderBeginFrame` names both as "try
/// again later".
const E_PENDING: HRESULT = HRESULT(0x8000_000A_u32.cast_signed());
const D3DERR_WASSTILLDRAWING: HRESULT = HRESULT(0x8876_021C_u32.cast_signed());
/// How long a picture waits for room. Ours: Windows itself takes a card away that does not answer for
/// two seconds (`TdrDelay`).
const PATIENCE: TimeSpan = TimeSpan::from_secs(3);
/// What the driver's buffers of the pictures under way may take, and how many there are in any case, so the
/// card always has the next one. Ours: 120 pictures of 1440p in 4:4:4 take 180 ms with two, four, eight or
/// any number of them, and 30 of a small video 3.4 ms with four and 2.9 with all \[measured\].
const UNDER_WAY_BYTES: u64 = 24_000_000;
const LEAST_UNDER_WAY: u64 = 4;

/// The pictures of `stored` size the card may have before it when another one comes.
pub(super) fn under_way(stored: FrameSize) -> u64 {
    let buffer = u64::from(stored.width) * u64::from(stored.height) * 3 / 2;
    (UNDER_WAY_BYTES / buffer.max(1)).max(LEAST_UNDER_WAY)
}

/// The bytes a slice's data ends at a multiple of (the DXVA specifications of H.264 and HEVC).
const CHUNK: usize = 128;
const START_CODE: [u8; 3] = [0, 0, 1];

/// What the driver is asked for one picture.
pub(super) trait Driver {
    /// Keeps other threads off the context until it drops.
    type Held;

    fn hold(&self) -> Self::Held;
    fn begin(&self) -> windows::core::Result<()>;
    /// Waits until the card has at most [`under_way`] pictures to do, for `patience` at most.
    fn follow(&self, patience: TimeSpan) -> Result<(), DecodeError>;
    /// Waits until the card is past all that is queued, for `patience` at most.
    fn catch_up(&self, patience: TimeSpan) -> Result<(), DecodeError>;
    /// A short wait, without a word to the card.
    fn rest(&self);
    /// The driver's buffer of `kind`: writable, and nobody else's, until the release.
    fn map(&self, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> windows::core::Result<*mut [u8]>;
    fn release(&self, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> windows::core::Result<()>;
    fn submit(&self, buffers: &[D3D11_VIDEO_DECODER_BUFFER_DESC]) -> windows::core::Result<()>;
    fn end(&self) -> windows::core::Result<()>;
}

/// Hands `picture`, whose slices lie in `sample`, to the driver (module doc).
pub(super) fn decode<D: Driver>(
    driver: &D,
    clock: &dyn Clock,
    picture: &Picture,
    sample: &[u8],
) -> Result<D::Held, DecodeError> {
    driver.follow(PATIENCE)?;
    let held = begin(driver, clock)?;
    let submitted = fill(driver, picture, sample);
    let ended = driver.end();
    submitted?;
    ended.map_err(|e| failed("DecoderEndFrame", &e))?;
    Ok(held)
}

/// Whether the driver has no room for a picture yet.
fn is_busy(code: HRESULT) -> bool {
    matches!(code, E_PENDING | D3DERR_WASSTILLDRAWING)
}

/// The context, held behind a begin that succeeded.
fn begin<D: Driver>(driver: &D, clock: &dyn Clock) -> Result<D::Held, DecodeError> {
    let started = clock.now();
    let mut is_past = false;
    loop {
        let held = driver.hold();
        let Err(error) = driver.begin() else { return Ok(held) };
        drop(held);
        let left = PATIENCE - clock.now().since(started);
        if !is_busy(error.code()) || left <= TimeSpan::ZERO {
            return Err(failed("DecoderBeginFrame", &error));
        }
        if std::mem::replace(&mut is_past, true) {
            driver.rest();
        } else {
            driver.catch_up(left)?;
        }
    }
}

/// Fills the buffers of `picture` and submits them together.
fn fill<D: Driver>(driver: &D, picture: &Picture, sample: &[u8]) -> Result<(), DecodeError> {
    let mut descs = [D3D11_VIDEO_DECODER_BUFFER_DESC::default(); 4];
    let mut count = 0;
    let mut add = |kind: D3D11_VIDEO_DECODER_BUFFER_TYPE, size: usize| {
        if let Some(desc) = descs.get_mut(count) {
            desc.BufferType = kind;
            desc.DataSize = u32::try_from(size).unwrap_or(0);
            count += 1;
        }
    };
    let parameters = match &picture.parameters {
        Parameters::Av1(p) => bytes(std::slice::from_ref(p)),
        Parameters::Hevc(p) => bytes(std::slice::from_ref(p)),
        Parameters::HevcRange(p) => bytes(std::slice::from_ref(p)),
        Parameters::H264(p) => bytes(std::slice::from_ref(p)),
    };
    let kind = D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS;
    add(kind, write(driver, kind, parameters)?);
    if let Some(matrices) = &picture.matrices {
        let matrices = match matrices {
            Matrices::Hevc(m) => bytes(std::slice::from_ref(m)),
            Matrices::H264(m) => bytes(std::slice::from_ref(m)),
        };
        let kind = D3D11_VIDEO_DECODER_BUFFER_INVERSE_QUANTIZATION_MATRIX;
        add(kind, write(driver, kind, matrices)?);
    }
    let is_av1 = matches!(picture.parameters, Parameters::Av1(_));
    let slices = picture
        .slices
        .iter()
        .map(|slice| (sample.get(slice.bytes.clone()).unwrap_or_default(), slice.tile));
    let kind = D3D11_VIDEO_DECODER_BUFFER_BITSTREAM;
    let mut stream = Mapped::of(driver, kind)?;
    let (size, control) = if is_av1 {
        tiles(stream.bytes(), slices)
    } else {
        short_slices(stream.bytes(), slices.map(|(slice, _)| slice))
    }
    .ok_or_else(|| empty("a sample larger than the decoder's buffer"))?;
    stream.give_back()?;
    add(kind, size);
    let kind = D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL;
    add(kind, write(driver, kind, &control)?);
    let descs = descs.get(..count).unwrap_or_default();
    driver.submit(descs).map_err(|e| failed("SubmitDecoderBuffers", &e))
}

/// Copies `data` into the driver's buffer of `kind`; the bytes it holds then.
fn write<D: Driver>(
    driver: &D,
    kind: D3D11_VIDEO_DECODER_BUFFER_TYPE,
    data: &[u8],
) -> Result<usize, DecodeError> {
    let mut buffer = Mapped::of(driver, kind)?;
    let target = buffer.bytes().get_mut(..data.len()).ok_or_else(|| empty("buffer size"))?;
    target.copy_from_slice(data);
    buffer.give_back()?;
    Ok(data.len())
}

/// A buffer of the driver, which it gets back in any case: by [`Self::give_back`], whose answer
/// counts, or when a step before it failed.
struct Mapped<'a, D: Driver> {
    driver: &'a D,
    kind: D3D11_VIDEO_DECODER_BUFFER_TYPE,
    bytes: *mut [u8],
    is_back: bool,
}

impl<'a, D: Driver> Mapped<'a, D> {
    fn of(driver: &'a D, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> Result<Self, DecodeError> {
        let bytes = driver.map(kind).map_err(|e| failed("GetDecoderBuffer", &e))?;
        Ok(Self { driver, kind, bytes, is_back: false })
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the driver handed the buffer out writable and to nobody else until the release, which
        // takes `self` (`give_back`) or drops it; the borrow of `self` keeps the bytes alone and alive.
        unsafe { &mut *self.bytes }
    }

    fn give_back(mut self) -> Result<(), DecodeError> {
        self.is_back = true;
        self.driver.release(self.kind).map_err(|e| failed("ReleaseDecoderBuffer", &e))
    }
}

impl<D: Driver> Drop for Mapped<'_, D> {
    fn drop(&mut self) {
        if !self.is_back
            && let Err(error) = self.driver.release(self.kind)
        {
            tracing::warn!(%error, "decode: a buffer of the driver was not released");
        }
    }
}

/// Writes the tiles into `buffer` one after the other; the bytes used and their `DXVA_Tile_AV1`
/// entries. `None` when they do not fit.
fn tiles<'b>(
    buffer: &mut [u8],
    tiles: impl Iterator<Item = (&'b [u8], (u16, u16))>,
) -> Option<(usize, Vec<u8>)> {
    let (mut at, mut control) = (0, Vec::new());
    for (tile, (row, column)) in tiles {
        buffer.get_mut(at..at + tile.len())?.copy_from_slice(tile);
        let mut entry = Av1Tile::zeroed();
        entry.data_offset = u32::try_from(at).ok()?;
        entry.data_size = u32::try_from(tile.len()).ok()?;
        (entry.row, entry.column) = (row, column);
        entry.anchor_frame = 0xff;
        control.extend_from_slice(bytes(&[entry]));
        at += tile.len();
    }
    Some((at + pad(buffer, at), control))
}

/// Writes the slices into `buffer`, each behind a start code; the bytes used and their short entries.
/// `None` when they do not fit.
fn short_slices<'b>(
    buffer: &mut [u8],
    slices: impl Iterator<Item = &'b [u8]>,
) -> Option<(usize, Vec<u8>)> {
    let (mut at, mut entries) = (0, Vec::new());
    for slice in slices {
        let mut entry = ShortSlice::zeroed();
        entry.location = u32::try_from(at).ok()?;
        for part in [&START_CODE[..], slice] {
            buffer.get_mut(at..at + part.len())?.copy_from_slice(part);
            at += part.len();
        }
        entry.bytes = u32::try_from(START_CODE.len() + slice.len()).ok()?;
        entries.push(entry);
    }
    // The padding belongs to the last slice.
    let padding = pad(buffer, at);
    if let Some(last) = entries.last_mut() {
        last.bytes += u32::try_from(padding).ok()?;
    }
    Some((at + padding, bytes(&entries).to_vec()))
}

/// Zeros behind the `used` bytes up to the next [`CHUNK`], as far as the buffer goes.
fn pad(buffer: &mut [u8], used: usize) -> usize {
    let end = used.next_multiple_of(CHUNK).min(buffer.len());
    let zeros = buffer.get_mut(used..end).unwrap_or_default();
    zeros.fill(0);
    zeros.len()
}

#[cfg(test)]
#[path = "submit_tests.rs"]
mod tests;
