//! The conversion pass: a captured frame to an NV12 or an AYUV texture for NVENC, in one compute
//! dispatch on the shared device (PL-06), timed by [`GpuTimer`] (PL-07, budget 300 us).
//!
//! - **4:4:4**: a converter made for [`OutputFormat::Ayuv`] writes luma and chroma of
//!   every output pixel into one packed plane, with the colour math of the 4:2:0 pass and no
//!   chroma mean. The same shader source compiled with `FULL_CHROMA` defined, so the two cannot
//!   drift apart. Handing NVENC the BGRA picture instead and letting it convert was measured
//!   beside this and lost: the same quality, colours one code value off, a longer encode.
//! - **Colour:** BT.709 matrix, limited range (luma 16 to 235, chroma 16 to 240), on the
//!   gamma-encoded sRGB values WGC delivers, which is what players assume for SDR AV1 tagged
//!   BT.709. Rounding to 8 bits is the UAV's float-to-UNORM conversion (nearest).
//! - **Chroma siting:** each chroma sample is the mean of its 2x2 block of output pixels (centre
//!   sited). The encoder signals nothing else, and our player reads it the same way. Checked
//!   against sampling the left column alone for a thin red crosshair on a dark ground: the mean
//!   with a player that reads it centred came out best on average (25.1 dB against 24.5 to 24.9
//!   dB), so the pass stays as it is. What a one-pixel coloured line loses is the 4:2:0 format's,
//!   not this filter's.
//! - **Scaling:** the [`ScalePlan`] of the source and output sizes (`size.rs`): texel loads when
//!   both axes are 1:1, bilinear taps over each output pixel's footprint otherwise. A source of
//!   another shape than the output lies in its middle between black bars.
//! - **HDR capture, SDR clip**: an FP16 scRGB source is tone-mapped to SDR in the same
//!   dispatch (module `tone`), each output pixel once, after its scaling taps, which the sampler
//!   averages in linear light; then the colour math above. The engine sets the map's state
//!   ([`Converter::set_tone`]). A BGRA8 source passes the tone map's branch untouched. An HDR clip
//!   (FP16 to P010 with PQ) is not built.
//!
//! Per frame the pass rewrites nothing but the bindings: the constants change only with the
//! source or output size, the source's format and the tone map's state. No call allocates
//! (RS-ENG-02). Two passes are timed after each look at the mean, so two a second in a session
//! ([`Converter::take_mean_gpu_us`]). The queries add no submission of their own and leave a
//! GPU-bound load's rate where it is; what they cost is the video thread's time \[measured\].

use bsp_model::units::{CaptureFormat, FrameSize};

use crate::error::GpuError;
use crate::later::timer::GpuTimer;
use crate::platform::compute::{ComputeShader, ConstantBuffer, LinearSampler, Pass, dispatch};
use crate::platform::{CaptureTexture, GpuDevice, OutputFormat, OutputTexture};
use crate::shaders;
use crate::size::ScalePlan;
use crate::tone::{self, ToneState};

/// 32-bit words of the shader's `Params` constant buffer (five 16-byte registers).
const WORDS: usize = 20;

/// Threads per group side (`numthreads(8, 8, 1)`); each thread writes a 2x2 block.
const GROUP_SIDE: u32 = 8;
/// The passes timed after each look at the mean (module doc).
const TIMED: u32 = 2;

/// The capture to NV12 or AYUV compute pass (module doc).
pub struct Converter {
    format: OutputFormat,
    shader: ComputeShader,
    constants: ConstantBuffer<WORDS>,
    sampler: LinearSampler,
    timer: GpuTimer,
    /// The passes still to time.
    to_time: u32,
    /// The tone map's state for an HDR source ([`Converter::set_tone`]).
    tone: ToneState,
    /// What the constant buffer holds: the scaling, the source format (with its levels) and the
    /// tone map's state.
    /// What the constants were made of: the plan, the source's surface, its format and the tone.
    plan: Option<(ScalePlan, FrameSize, CaptureFormat, ToneState)>,
}

impl Converter {
    /// A converter that writes textures of `format`.
    pub fn new(device: &GpuDevice, format: OutputFormat) -> Result<Self, GpuError> {
        let shader = match format {
            OutputFormat::Nv12 => shaders::CONVERT,
            OutputFormat::Ayuv => shaders::CONVERT_444,
        };
        Ok(Self {
            format,
            shader: ComputeShader::new(device, shader)?,
            constants: ConstantBuffer::new(device)?,
            sampler: LinearSampler::new(device)?,
            timer: GpuTimer::new(device)?,
            to_time: TIMED,
            tone: ToneState::SDR,
            plan: None,
        })
    }

    /// Sets the tone map's state for the next conversions of an HDR source (module `tone`, Peak
    /// and state); [`ToneState::SDR`] until the first call. The constants change at the next
    /// conversion, and only when the state did.
    pub fn set_tone(&mut self, state: ToneState) {
        self.tone = state;
    }

    /// Queues the conversion of `source` into `target`, scaled to fit it. Nothing waits;
    /// NVENC reads `target` after the dispatch because both use the one immediate context.
    pub fn convert(
        &mut self,
        device: &GpuDevice,
        source: &CaptureTexture,
        target: &OutputTexture,
    ) -> Result<(), GpuError> {
        if target.format() != self.format {
            return Err(GpuError::Unsupported("a target of another format than the converter's"));
        }
        let (src, dst, colour, tone) = (source.size(), target.size(), source.format(), self.tone);
        let whole = source.surface_size();
        let planned = self.plan.is_some_and(|(plan, surface, format, state)| {
            (plan.src, plan.dst, surface) == (src, dst, whole) && format == colour && state == tone
        });
        if !planned {
            let plan = ScalePlan::new(src, dst)?;
            self.constants.update(device, &constants(&plan, whole, colour, tone));
            self.plan = Some((plan, whole, colour, tone));
        }
        let groups = [(dst.width / 2).div_ceil(GROUP_SIDE), (dst.height / 2).div_ceil(GROUP_SIDE)];
        self.timer.poll(device)?;
        if self.to_time > 0 {
            self.to_time -= 1;
            self.timer.begin(device);
        }
        let pass = Pass {
            shader: &self.shader,
            constants: &self.constants,
            sampler: Some(&self.sampler),
            sources: source.srv_slot(),
            targets: target.uav_slots(),
        };
        dispatch(device, &pass, groups);
        self.timer.end(device);
        Ok(())
    }

    /// The mean GPU time of the conversions timed since the last call, in microseconds
    /// (`PipelineStats::convert_gpu_us`); `None` without a sample. The next two are timed
    /// for the next call.
    pub fn take_mean_gpu_us(&mut self) -> Option<u32> {
        self.to_time = TIMED;
        self.timer.take_mean_us()
    }
}

/// The `Params` constant buffer of `convert.hlsl` for `plan` over a `surface` of `format` in
/// `tone`.
fn constants(
    plan: &ScalePlan,
    surface: FrameSize,
    format: CaptureFormat,
    tone: ToneState,
) -> [u32; WORDS] {
    let inverse =
        |side: u32| u16::try_from(side).map_or(0.0, |side| 1.0 / f32::from(side)).to_bits();
    let [t0, t1, t2, t3] = tone::constants(format, tone);
    [
        plan.dst.width,
        plan.dst.height,
        plan.src.width,
        plan.src.height,
        plan.scale[0].to_bits(),
        plan.scale[1].to_bits(),
        inverse(surface.width),
        inverse(surface.height),
        plan.taps[0],
        plan.taps[1],
        u32::from(plan.is_direct()),
        0,
        t0,
        t1,
        t2,
        t3,
        plan.at[0],
        plan.at[1],
        plan.picture.width,
        plan.picture.height,
    ]
}
