//! Small RGBA pictures of decoded ones ([`Shrinker`]): the stills of the library and the cells of a
//! film strip. The card averages and converts; only the small picture is read back, tens of KB in
//! place of a frame's megabytes.
//!
//! - **The picture** is the one the CPU made before: every output pixel is the mean of its box of
//!   the source, chroma from its own plane, then converted with the stream's matrix and range. The
//!   sums are whole numbers, so only the last rounding can differ.
//! - **In flight.** Up to [`IN_FLIGHT`] pictures wait for the card at once: [`Shrinker::submit`]
//!   queues one, [`Shrinker::take`] gives them in the same order. The caller of a single still takes
//!   it right away; one that makes many keeps the card busy.
//! - **It waits.** `take` waits for the card, the one call of this crate that does: a still is made on
//!   a worker thread, never on a pipeline's. The device is free meanwhile (`platform::fence`), also
//!   while a driver whose card is done still needs a moment for the copy ([`patiently`]).

use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;

use crate::error::GpuError;
use crate::later::pending::PendingRing;
use crate::platform::compute::{ComputeShader, ConstantBuffer, Pass, dispatch};
use crate::platform::fence::{Fence, PATIENCE};
use crate::platform::masks::MaskBuffers;
use crate::platform::{GpuDevice, PictureFormat, PictureLease};
use crate::shaders;

/// How many small pictures may wait at once. Ours: the card is ahead of the reading CPU by then.
pub const IN_FLIGHT: usize = 4;

const WORDS: usize = 12;
/// Threads per group side (`numthreads(8, 8, 1)`).
const GROUP_SIDE: u32 = 8;

/// The weights of red and blue in the stream's luma, and whether its codes use the full range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub kr: f32,
    pub kb: f32,
    pub full_range: bool,
}

/// Makes small pictures (module doc). It holds a buffer for one and [`IN_FLIGHT`] copies of it, as
/// large as the largest so far.
pub struct Shrinker {
    shader: ComputeShader,
    constants: ConstantBuffer<WORDS>,
    held: Option<[u32; WORDS]>,
    buffers: MaskBuffers,
    fence: Fence,
    /// Each with its mark on the fence.
    waiting: PendingRing<(FrameSize, u64), IN_FLIGHT>,
}

impl Shrinker {
    pub fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        Ok(Self {
            shader: ComputeShader::new(device, shaders::SHRINK)?,
            constants: ConstantBuffer::new(device)?,
            held: None,
            buffers: MaskBuffers::new(device, 1, 0)?,
            fence: Fence::new(device)?,
            waiting: PendingRing::new(),
        })
    }

    /// How many pictures wait to be taken.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Whether a picture of `size` can be queued behind the ones that wait: fewer than [`IN_FLIGHT`],
    /// and none when it is larger than any before.
    pub fn has_room(&self, size: FrameSize) -> bool {
        self.waiting.len() == 0 || (self.waiting.len() < IN_FLIGHT && self.holds(words_of(size)))
    }

    /// Whether the buffers are large enough for a picture of `words`.
    fn holds(&self, words: usize) -> bool {
        words <= self.buffers.words() && self.buffers.slots() > 0
    }

    /// Queues `source` at `size`, no side of it zero, when there [is room](Self::has_room).
    pub fn submit(
        &mut self,
        device: &GpuDevice,
        source: &PictureLease,
        size: FrameSize,
        colours: Colours,
    ) -> Result<(), GpuError> {
        if size.width == 0 || size.height == 0 {
            return Err(GpuError::InvalidSize { size, why: "a picture has pixels" });
        }
        if !self.has_room(size) {
            return Err(GpuError::Unsupported("a small picture without room"));
        }
        let words = words_of(size);
        if !self.holds(words) {
            self.buffers = MaskBuffers::new(device, words, IN_FLIGHT)?;
        }
        let constants = constants(source, size, colours);
        if self.held != Some(constants) {
            self.constants.update(device, &constants);
            self.held = Some(constants);
        }
        let views: &[Option<ID3D11ShaderResourceView>; 2] = source.views();
        let pass = Pass {
            shader: &self.shader,
            constants: &self.constants,
            sampler: None,
            sources: views,
            targets: self.buffers.uav_slot(),
        };
        let groups = [size.width.div_ceil(GROUP_SIDE), size.height.div_ceil(GROUP_SIDE)];
        dispatch(device, &pass, groups);
        let slot = self.waiting.push((size, self.fence.next()));
        self.buffers.copy_to_staging(device, slot);
        self.fence.mark(device).map(drop).inspect_err(|_| self.waiting.complete(slot))
    }

    /// The picture that was queued first and its size, waiting for the card; `None` when none is
    /// queued. Rows from the top, without padding.
    pub fn take(&mut self, device: &GpuDevice) -> Result<Option<(FrameSize, Vec<u8>)>, GpuError> {
        let Some((slot, (size, mark))) = self.waiting.oldest() else { return Ok(None) };
        let bytes = |words: &[u32]| {
            let words = words.get(..words_of(size)).unwrap_or_default();
            words.iter().flat_map(|word| word.to_le_bytes()).collect()
        };
        let (fence, buffers) = (&mut self.fence, &self.buffers);
        let mut own = Some(mark);
        let catch_up = |patience| {
            let mark = own.take().map_or_else(|| fence.mark(device), Ok)?;
            fence.wait(mark, patience)
        };
        let pixels = patiently(&QpcClock, catch_up, || buffers.read(device, slot, bytes));
        self.waiting.complete(slot);
        Ok(Some((size, pixels?)))
    }
}

fn words_of(size: FrameSize) -> usize {
    usize::try_from(u64::from(size.width) * u64::from(size.height)).unwrap_or(usize::MAX)
}

/// What `read` gives once it gives something: `catch_up` waits for the card before each try, for
/// [`PATIENCE`] in all.
fn patiently<R>(
    clock: &dyn Clock,
    mut catch_up: impl FnMut(TimeSpan) -> Result<(), GpuError>,
    mut read: impl FnMut() -> Result<Option<R>, GpuError>,
) -> Result<R, GpuError> {
    let started = clock.now();
    loop {
        let left = PATIENCE - clock.now().since(started);
        if left <= TimeSpan::ZERO {
            return Err(GpuError::Missing("the card's answer"));
        }
        catch_up(left)?;
        if let Some(read) = read()? {
            return Ok(read);
        }
    }
}

/// The `Params` of `shrink.hlsl`.
fn constants(source: &PictureLease, size: FrameSize, colours: Colours) -> [u32; WORDS] {
    let shown = source.shown();
    let (kind, code) = match source.format() {
        PictureFormat::Nv12 => (0, 255.0_f32),
        // The ten bits stand at the top of the word: whole steps of 64.
        PictureFormat::P010 => (0, 65_535.0),
        PictureFormat::Ayuv => (1, 255.0),
        PictureFormat::Y410 => (2, 1_023.0),
    };
    let to_eight = match source.format() {
        PictureFormat::Nv12 | PictureFormat::Ayuv => 1.0_f32,
        PictureFormat::P010 => 1.0 / 256.0,
        PictureFormat::Y410 => 0.25,
    };
    let chroma = if source.format().is_full_chroma() {
        shown
    } else {
        FrameSize::new(shown.width.div_ceil(2), shown.height.div_ceil(2))
    };
    [
        size.width,
        size.height,
        shown.width,
        shown.height,
        chroma.width,
        chroma.height,
        kind,
        code.to_bits(),
        to_eight.to_bits(),
        colours.kr.to_bits(),
        colours.kb.to_bits(),
        u32::from(colours.full_range),
    ]
}

#[cfg(test)]
#[path = "shrink_tests.rs"]
mod tests;
