//! Video decode on NVIDIA GPUs: NVDEC through the driver's `nvcuvid.dll`, with the CUDA driver
//! API (`nvcuda.dll`) for memory and the GL interop.
//!
//! - **What it does.** [`NvDecoder`] takes one MP4 sample at a time and gives each shown frame
//!   as a [`GpuFrame`]: NV12 (8-bit) or P016 (10-bit), or the three planes of a 4:4:4 stream
//!   in a buffer of the stream's own pool in video memory. [`interop`] puts a frame
//!   into the player's GL textures, on the GPU when CUDA can register them (tier 1), through
//!   pinned host memory otherwise (tier 2).
//! - **Which device.** The CUDA device of the adapter the process decodes on (`crate::gpu`),
//!   named by `cuD3D11GetDevice` from its DXGI interface ([`context`]).
//! - **When.** [`session`] opens a stream: the driver loads ([`library`]), the decoder's caps
//!   take the stream's codec, chroma, bit depth and size, and the decoder is made. Each no is a
//!   `DecodeError` with its sentence; nothing decodes in its place.
//! - **Lifetimes (UM-02).** A stream's decoder, parser, CUDA stream and pool go when the stream
//!   closes and its last frame drops; all of them hold the device's primary context
//!   ([`context`]), released by the last. The DLLs stay loaded ([`library`]).
//! - **Declarations.** `cuda_sys` and `cuvid_sys` are transcribed from the headers in
//!   `vendor/nvdec/` and checked against them by `layout_tests`.
//!
//! Placement: a `platform/` module, because raw pointers stay in `platform/` (RS-DONT-03,
//! RL007); the loading pattern is copied from bsp-encode, which the app may not link (RL006).
#![expect(
    unsafe_code,
    reason = "NVDEC's and CUDA's C APIs; each block is one documented call inside a safe wrapper"
)]

mod context;
mod cuda_sys;
mod cuvid_sys;
mod decoder;
mod frame;
pub(crate) mod interop;
mod library;
mod session;

#[cfg(test)]
mod layout_tests;

use std::sync::Arc;

use cuda_sys::CuDevice;

#[cfg(feature = "test-support")]
pub(crate) use context::release_kept;
pub(crate) use context::{Context, ContextError, CudaError};
pub(crate) use decoder::NvDecoder;
pub use frame::{GpuFrame, Layout, MAX_PLANES};
pub use interop::{Interop, Textures, Tier};
pub(crate) use library::LoadError;
pub(crate) use session::{NvdecSession, failed, full_chroma};

use bsp_model::clip::VideoCodec;
use bsp_model::control::CodecSupport;
use context::check;
use cuvid_sys::{
    CUDA_VIDEO_CHROMA_FORMAT_420, CUDA_VIDEO_CHROMA_FORMAT_444, CUDA_VIDEO_CODEC_AV1,
    CUDA_VIDEO_CODEC_H264, CUDA_VIDEO_CODEC_HEVC, CUDA_VIDEO_SURFACE_FORMAT_NV12,
    CUDA_VIDEO_SURFACE_FORMAT_P016, CUDA_VIDEO_SURFACE_FORMAT_YUV444,
    CUDA_VIDEO_SURFACE_FORMAT_YUV444_16BIT, CuvidDecodeCaps, Zeroable,
};

use crate::error::Refusal;

/// The clip's video as the decoder needs to know it before the first sample: from the record of
/// its sample entry (`av1C`, `hvcC` or `avcC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stream {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    /// 4:4:4: a chroma sample per pixel; 4:2:0 otherwise.
    pub full_chroma: bool,
}

/// NVDEC's name for a codec (`cudaVideoCodec`).
const fn cuvid_codec(codec: VideoCodec) -> u32 {
    match codec {
        VideoCodec::Av1 => CUDA_VIDEO_CODEC_AV1,
        VideoCodec::Hevc => CUDA_VIDEO_CODEC_HEVC,
        VideoCodec::H264 => CUDA_VIDEO_CODEC_H264,
    }
}

impl Stream {
    /// NVDEC's name for the stream's codec (`cudaVideoCodec`).
    pub(crate) const fn cuvid_codec(&self) -> u32 {
        cuvid_codec(self.codec)
    }

    /// NVDEC's name for the stream's chroma format (`cudaVideoChromaFormat`).
    pub(crate) const fn cuvid_chroma(&self) -> u32 {
        chroma_format(self.full_chroma)
    }

    /// The surface format the player maps the stream's frames in (`cudaVideoSurfaceFormat`): the
    /// stream's own chroma format, never a 4:2:0 picture of a 4:4:4 stream.
    pub(crate) const fn surface_format(&self) -> u32 {
        surface_format(self.full_chroma, self.bit_depth)
    }
}

const fn chroma_format(full_chroma: bool) -> u32 {
    if full_chroma { CUDA_VIDEO_CHROMA_FORMAT_444 } else { CUDA_VIDEO_CHROMA_FORMAT_420 }
}

const fn surface_format(full_chroma: bool, bit_depth: u8) -> u32 {
    match (full_chroma, bit_depth > 8) {
        (false, false) => CUDA_VIDEO_SURFACE_FORMAT_NV12,
        (false, true) => CUDA_VIDEO_SURFACE_FORMAT_P016,
        (true, false) => CUDA_VIDEO_SURFACE_FORMAT_YUV444,
        (true, true) => CUDA_VIDEO_SURFACE_FORMAT_YUV444_16BIT,
    }
}

/// What the GPU's decoder takes for one codec in one chroma format at one bit depth
/// (`CUVIDDECODECAPS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Caps {
    pub supported: bool,
    pub min: (u32, u32),
    pub max: (u32, u32),
    /// The most 16x16 macroblocks of a frame.
    pub max_blocks: u32,
    /// The output formats, a bit per `cudaVideoSurfaceFormat`: bit 0 NV12, bit 1 P016, bit 2
    /// planar 4:4:4, bit 3 planar 4:4:4 in 16-bit samples.
    pub formats: u16,
}

impl Caps {
    /// Why the decoder cannot take `stream`, or `None` when it can.
    pub(crate) fn refusal(&self, stream: &Stream) -> Option<Refusal> {
        let blocks = stream.width.div_ceil(16) * stream.height.div_ceil(16);
        let format = 1_u16 << stream.surface_format();
        // What the stream asks beyond plain 8-bit 4:2:0 is what a decoder lacks first.
        let beyond = if stream.full_chroma {
            Refusal::FullChroma
        } else if stream.bit_depth > 8 {
            Refusal::BitDepth
        } else {
            Refusal::Codec
        };
        if !self.supported || self.formats & format == 0 {
            Some(beyond)
        } else if stream.width < self.min.0
            || stream.height < self.min.1
            || stream.width > self.max.0
            || stream.height > self.max.1
            || blocks > self.max_blocks
        {
            Some(Refusal::Size)
        } else {
            None
        }
    }
}

/// Why a clip could not open on the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenError {
    Load(LoadError),
    Cuda(CudaError),
}

impl From<ContextError> for OpenError {
    fn from(error: ContextError) -> Self {
        match error {
            ContextError::Load(error) => Self::Load(error),
            ContextError::Cuda(error) => Self::Cuda(error),
        }
    }
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load(error) => error.fmt(f),
            Self::Cuda(error) => error.fmt(f),
        }
    }
}

/// The real GPU behind the open of a stream: its CUDA device, and the context it retains
/// between the caps check and the decoder.
pub(crate) struct NvdecGpu {
    device: CuDevice,
    context: Option<Arc<Context>>,
}

impl NvdecGpu {
    pub(crate) fn new(device: CuDevice) -> Self {
        Self { device, context: None }
    }

    fn context(&mut self) -> Result<Arc<Context>, ContextError> {
        if let Some(context) = &self.context {
            return Ok(Arc::clone(context));
        }
        let context = Context::retain(self.device)?;
        self.context = Some(Arc::clone(&context));
        Ok(context)
    }

    /// Loads the driver, retains the context and reads the decoder's caps for `stream`.
    pub(crate) fn caps(&mut self, stream: &Stream) -> Result<Caps, OpenError> {
        let context = self.context()?;
        decoder_caps(&context, stream.cuvid_codec(), stream.cuvid_chroma(), stream.bit_depth)
    }

    /// Makes the decoder for the stream with decoder header `config`, with a pool of
    /// `pool_frames`.
    pub(crate) fn open(
        &mut self,
        stream: &Stream,
        config: &[u8],
        pool_frames: usize,
    ) -> Result<NvDecoder, OpenError> {
        let context = self.context()?;
        NvDecoder::open(context, stream, config, pool_frames)
    }
}

/// `cuvidGetDecoderCaps` for one codec, chroma format and bit depth on `context`'s device.
fn decoder_caps(
    context: &Context,
    codec: u32,
    chroma: u32,
    bit_depth: u8,
) -> Result<Caps, OpenError> {
    let current = context.current().map_err(OpenError::Cuda)?;
    let mut caps = CuvidDecodeCaps::zeroed();
    caps.codec_type = codec;
    caps.chroma_format = chroma;
    caps.bit_depth_minus8 = u32::from(bit_depth.saturating_sub(8));
    // SAFETY: the struct is a live local with its inputs set; the context is current.
    let status = unsafe { (current.api().get_decoder_caps)(&raw mut caps) };
    check("cuvidGetDecoderCaps", status).map_err(OpenError::Cuda)?;
    Ok(Caps {
        supported: caps.is_supported != 0,
        min: (u32::from(caps.min_width), u32::from(caps.min_height)),
        max: (caps.max_width, caps.max_height),
        max_blocks: caps.max_mb_count,
        formats: caps.output_format_mask,
    })
}

/// What the caps of a codec's 4:4:4 decode at 8 and at 10 bits come to: a depth counts when
/// the decoder takes it and hands out 4:4:4 surfaces of it, and 10 bits only on top of 8.
fn full_chroma_depths(eight: &Caps, ten: &Caps) -> CodecSupport {
    let plays = |caps: &Caps, bit_depth: u8| {
        caps.supported && caps.formats & (1 << surface_format(true, bit_depth)) != 0
    };
    match (plays(eight, 8), plays(ten, 10)) {
        (false, _) => CodecSupport::No,
        (true, false) => CodecSupport::EightBit,
        (true, true) => CodecSupport::TenBit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPS: Caps = Caps {
        supported: true,
        min: (48, 16),
        max: (8192, 8192),
        max_blocks: 262_144,
        formats: 0b11,
    };

    #[test]
    fn the_caps_refuse_what_the_decoder_cannot_take() {
        let stream = Stream {
            codec: VideoCodec::Av1,
            width: 2560,
            height: 1440,
            bit_depth: 8,
            full_chroma: false,
        };
        assert_eq!(CAPS.refusal(&stream), None);
        assert_eq!(Caps { supported: false, ..CAPS }.refusal(&stream), Some(Refusal::Codec));
        assert_eq!(Caps { max: (1920, 1080), ..CAPS }.refusal(&stream), Some(Refusal::Size));
        assert_eq!(Caps { max_blocks: 3600, ..CAPS }.refusal(&stream), Some(Refusal::Size));
        assert_eq!(CAPS.refusal(&Stream { width: 32, ..stream }), Some(Refusal::Size));
        let ten_bit = Stream { bit_depth: 10, ..stream };
        assert_eq!(Caps { formats: 0b01, ..CAPS }.refusal(&ten_bit), Some(Refusal::BitDepth));
        assert_eq!(Caps { formats: 0b10, ..CAPS }.refusal(&ten_bit), None);
        // A 4:4:4 stream needs a 4:4:4 surface: NV12 and P016 alone do not take it.
        let full = Stream { full_chroma: true, ..stream };
        let full_ten = Stream { bit_depth: 10, ..full };
        assert_eq!(CAPS.refusal(&full), Some(Refusal::FullChroma));
        assert_eq!(Caps { formats: 0b0100, ..CAPS }.refusal(&full), None);
        assert_eq!(Caps { formats: 0b0100, ..CAPS }.refusal(&full_ten), Some(Refusal::FullChroma));
        assert_eq!(Caps { formats: 0b1000, ..CAPS }.refusal(&full_ten), None);
        assert_eq!(Caps { supported: false, ..CAPS }.refusal(&full_ten), Some(Refusal::FullChroma));
    }

    #[test]
    fn a_full_chroma_depth_counts_when_the_decoder_takes_it_and_maps_it_as_such() {
        let none = Caps { supported: false, ..CAPS };
        let planar = Caps { formats: 0b0111, ..CAPS };
        let planar16 = Caps { formats: 0b1010, ..CAPS };
        assert_eq!(full_chroma_depths(&planar, &planar16), CodecSupport::TenBit);
        assert_eq!(full_chroma_depths(&planar, &none), CodecSupport::EightBit);
        assert_eq!(full_chroma_depths(&planar, &planar), CodecSupport::EightBit);
        assert_eq!(full_chroma_depths(&none, &planar16), CodecSupport::No);
        // A decoder that takes the stream but only hands out 4:2:0 pictures of it does not count.
        assert_eq!(full_chroma_depths(&CAPS, &CAPS), CodecSupport::No);
    }
}
