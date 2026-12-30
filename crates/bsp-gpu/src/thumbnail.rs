//! Thumbnails of captured frames for the engine's black-capture check (PL-09): the frame reduced
//! to at most [`THUMBNAIL_SIDE`] pixels a side, read back a few KB at a time without waiting
//! (PL-06).
//!
//! - **Reduction:** each texel of the thumbnail is the mean of a block of the frame (16 x 16
//!   pixels at 1440p, 32 x 32 at 2160p), summed as integers by a compute shader
//!   (`shaders/thumbnail.hlsl`) and rounded to nearest. A frame of one colour gives a thumbnail
//!   of that colour exactly; a dark scene or a dark screen with text gives blocks of different
//!   means. What counts as one colour is the engine's decision (`bsp-engine`, `frame::content`).
//!   The sizes are those of a mip chain's levels (`thumbnail_level`): each halving rounds down,
//!   so up to a block's width less one at the right and bottom edge is left out.
//! - **Calls:** one dispatch that writes the thumbnail-sized target, a copy of it into a staging
//!   texture, and later a `Map` with `DO_NOT_WAIT`. The dispatch binds compute state, so the pass
//!   runs on the thread that owns the compute binds, the conversion thread (crate doc, Threads).
//!   The shader is compiled in [`Thumbnails::new`].
//! - **Ring:** the staging textures are a ring of [`READBACK_SLOTS`] with the region pass's
//!   bookkeeping (`PendingRing`): a result is read about two submissions
//!   later, a fourth submission before any read overwrites the oldest and counts it, and a frame
//!   size change discards what is pending (counted too, [`Thumbnails::dropped`]).
//! - **Cost:** the pass holds four thumbnail-sized textures, about 0.2 MB at 1440p. It reads the
//!   capture texture where it is: the first version copied the frame into a mip chain of its own
//!   and let `GenerateMips` reduce it, which held the frame's size plus a third again (21 MB of
//!   the process's private bytes at 1440p). The pass is timed
//!   like the conversion ([`Thumbnails::take_mean_gpu_us`]). Submit and poll allocate nothing
//!   once the target exists for the frame size.
//! - **HDR**: an FP16 frame's block is averaged in linear light and its mean tone-mapped
//!   to SDR bytes (module `tone`, in the engine's state, [`Thumbnails::set_tone`]), as the
//!   conversion averages its scaling taps, so an HDR game's thumbnails show what its clip shows
//!   and a frame of one colour still gives one colour. Mapping each texel before the sum, as the
//!   region pass does, cost 65 us at 1440p and 232 us at 2160p against 27 and 89 us for BGRA8
//!   \[measured: `thumbnail_gpu_time_at_1440p_and_2160p`\]; the mean of a block needs
//!   one map.
//! - **Brightest channel** (the engine's latch): each texel's alpha byte is the brightest
//!   channel of its block's linear mean in hundredths of the SDR white ([`ALPHA_PER_WHITE`]),
//!   rounded up and at most 255, taken before the tone map, so it tells SDR content (at most the
//!   white) from HDR highlights whatever state the map is in. A BGRA8 frame holds nothing above
//!   its white and writes 0. The alpha was a constant 255 before, which nothing read.

mod platform;

use bsp_model::detect::FrameView;
use bsp_model::time::Timestamp;
use bsp_model::units::{CaptureFormat, FrameSize};

use crate::error::GpuError;
use crate::pending::PendingRing;
use crate::platform::compute::{ComputeShader, ConstantBuffer, FloatRules, Pass, dispatch};
use crate::platform::{CaptureTexture, GpuDevice};
use crate::regions::READBACK_SLOTS;
use crate::timer::GpuTimer;
use crate::tone::{self, ToneState};
use platform::Target;

const SHADER: &str = include_str!("shaders/thumbnail.hlsl");

/// The side of a thread group in texels (`numthreads(8, 8, 1)` in `thumbnail.hlsl`).
const GROUP_SIDE: u32 = 8;

/// The words of the `Shape` constant buffer in `thumbnail.hlsl`: the block's side, the
/// thumbnail's width and height, one unused, and the tone map's levels.
const WORDS: usize = 4 + tone::WORDS;

/// The longest side of a thumbnail: the first mip level whose sides are both at most this many
/// pixels. Our own size: 160 x 90 blocks at 1440p, small enough to read and scan at 2 Hz.
pub const THUMBNAIL_SIDE: u32 = 160;

/// A thumbnail texel's alpha byte at a block whose brightest channel is the SDR white (module
/// doc, Brightest channel).
pub const ALPHA_PER_WHITE: u8 = 100;

/// The mip level of a `frame`-sized chain that has the thumbnail's size, and that size: each
/// level halves both sides, rounding down, and never goes below one pixel. A block of the frame
/// is 2^level pixels a side.
pub(crate) fn thumbnail_level(frame: FrameSize) -> (u32, FrameSize) {
    let (mut width, mut height, mut level) = (frame.width.max(1), frame.height.max(1), 0);
    while width > THUMBNAIL_SIDE || height > THUMBNAIL_SIDE {
        width = (width / 2).max(1);
        height = (height / 2).max(1);
        level += 1;
    }
    (level, FrameSize::new(width, height))
}

/// The thumbnail pass (module doc).
pub struct Thumbnails {
    shader: ComputeShader,
    constants: ConstantBuffer<WORDS>,
    /// The target for the frame size seen last.
    target: Option<Target>,
    /// The tone map's state for an HDR source ([`Thumbnails::set_tone`]).
    tone: ToneState,
    /// The source format and tone map's state the constant buffer holds.
    held: (CaptureFormat, ToneState),
    pending: PendingRing<Timestamp, READBACK_SLOTS>,
    /// Results discarded by a frame size change.
    discarded: u64,
    timer: GpuTimer,
}

impl Thumbnails {
    pub fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        Ok(Self {
            shader: ComputeShader::compile(
                device,
                "thumbnail",
                &[tone::SOURCE, SHADER].concat(),
                FloatRules::Fast,
            )?,
            constants: ConstantBuffer::new(device)?,
            target: None,
            tone: ToneState::SDR,
            held: (CaptureFormat::Bgra8, ToneState::SDR),
            pending: PendingRing::new(),
            discarded: 0,
            timer: GpuTimer::new(device)?,
        })
    }

    /// Sets the tone map's state for the next thumbnails of an HDR source (module `tone`, Peak and
    /// state); [`ToneState::SDR`] until the first call.
    pub fn set_tone(&mut self, state: ToneState) {
        self.tone = state;
    }

    /// Queues the thumbnail of `source`, tagged with the frame's time.
    pub fn submit(
        &mut self,
        device: &GpuDevice,
        source: &CaptureTexture,
        tag: Timestamp,
    ) -> Result<(), GpuError> {
        let (frame, held) = (source.size(), (source.format(), self.tone));
        let resized = self.target.as_ref().is_none_or(|target| target.frame() != frame);
        let (level, size) = thumbnail_level(frame);
        if resized {
            // Results of the old size go with its staging textures.
            while let Some((slot, _)) = self.pending.oldest() {
                self.pending.complete(slot);
                self.discarded += 1;
            }
            self.target = Some(Target::new(device, frame, size, READBACK_SLOTS)?);
        }
        if resized || held != self.held {
            let [t0, t1, t2, t3] = tone::constants(held.0, held.1);
            let words = [1 << level, size.width, size.height, 0, t0, t1, t2, t3];
            self.constants.update(device, &words);
            self.held = held;
        }
        let Some(target) = self.target.as_ref() else { return Ok(()) };
        let size = target.size();
        // At most 160 texels a side, so 20 groups: far inside D3D11's limit per dimension.
        let groups = [size.width.div_ceil(GROUP_SIDE), size.height.div_ceil(GROUP_SIDE)];
        let pass = Pass {
            shader: &self.shader,
            constants: &self.constants,
            sampler: None,
            sources: source.srv_slot(),
            targets: target.uav_slot(),
        };
        self.timer.poll(device)?;
        self.timer.begin(device);
        dispatch(device, &pass, groups);
        self.timer.end(device);
        let slot = self.pending.push(tag);
        target.copy_to_staging(device, slot);
        device.flush();
        Ok(())
    }

    /// Blocks until the oldest pending thumbnail can be read; the tests' only.
    #[cfg(test)]
    pub(crate) fn finish(&self, device: &GpuDevice) {
        let (slot, _) = self.pending.oldest().expect("a pending pass");
        self.target.as_ref().expect("a target").finish(device, slot);
    }

    /// Hands the oldest finished thumbnail to `read` and returns its tag with what `read`
    /// returned; `None` while the GPU has not finished it or nothing is pending. Never waits.
    pub fn poll<R>(
        &mut self,
        device: &GpuDevice,
        read: impl FnOnce(FrameView<'_>) -> R,
    ) -> Result<Option<(Timestamp, R)>, GpuError> {
        let Some(target) = self.target.as_ref() else { return Ok(None) };
        let Some((slot, tag)) = self.pending.oldest() else { return Ok(None) };
        let Some(result) = target.read(device, slot, read)? else { return Ok(None) };
        self.pending.complete(slot);
        Ok(Some((tag, result)))
    }

    /// Results overwritten before they were read, or discarded by a size change (module doc,
    /// Ring).
    pub fn dropped(&self) -> u64 {
        self.pending.dropped() + self.discarded
    }

    /// The mean GPU time of the passes since the last call, in microseconds.
    pub fn take_mean_gpu_us(&mut self) -> Option<u32> {
        self.timer.take_mean_us()
    }
}

#[cfg(test)]
#[path = "thumbnail_measure_tests.rs"]
mod measure_tests;
#[cfg(test)]
#[path = "thumbnail_tests.rs"]
mod tests;
