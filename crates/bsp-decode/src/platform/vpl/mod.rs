//! Video decode on Intel GPUs: oneVPL's decoder in the GPU runtime `libmfx64-gen.dll`, which
//! `bsp_sdk::vpl` finds in the adapter's Driver Store folder and loads with no dispatcher.
//! \[untested\] as a whole on an Intel GPU; the tests run the session against a fake runtime
//! (`session_tests`).
//!
//! - **Hardware only.** The runtime loaded is Intel's GPU runtime, and the session must say so:
//!   `MFXQueryIMPL` answers a hardware implementation, or the open refuses with
//!   `Runtime(Missing)` before anything is decoded ([`runtime`]). A query or an init that answers
//!   `MFX_WRN_PARTIAL_ACCELERATION` (part of the work on the CPU) is a refusal too. No
//!   software implementation is ever used, not as a fallback and not in tests.
//! - **The open** ([`stream`]): the session on the adapter (`MFXInitialize` with D3D11 and the
//!   adapter's DXGI index), the stream's parameters from its own record and
//!   `MFXVideoDECODE_DecodeHeader` on the decoder header, `MFXVideoDECODE_Query` (a no becomes the
//!   refusal it is: codec, 4:4:4, bit depth or size), `MFXVideoDECODE_Init`.
//! - **Frames** ([`session`]): `MFXVideoDECODE_DecodeFrameAsync` with the runtime's own output
//!   surfaces (API 2.0: no working surface of ours) in system memory
//!   (`MFX_IOPATTERN_OUT_SYSTEM_MEMORY`), `AsyncDepth` 1; each surface is mapped, copied into a
//!   [`crate::HostPicture`] ([`picture`]) and released, so the seam hands out `Decoded::Host`.
//! - **What it plays in 4:4:4** ([`full_chroma`]): `Query` per codec in AYUV and Y410.
//!
//! Placement: a `platform/` module, because raw pointers stay in `platform/` (RS-DONT-03, RL007).
#![expect(
    unsafe_code,
    reason = "oneVPL's C API and DXGI; each block is one documented call inside a safe wrapper"
)]

mod picture;
mod runtime;
mod session;
mod stream;

#[cfg(test)]
mod session_tests;

use bsp_media::VideoConfig;
use bsp_media::codec::av1::Chroma;
use bsp_model::clip::VideoCodec;
use bsp_model::control::{CodecSupport, EncodeSupport, FullChroma};
use bsp_sdk::vpl::library::VplLibrary;

pub(crate) use session::VplSession;
use session::busy_pause;
use stream::Stream;

use crate::error::DecodeError;
use crate::gpu::Gpu;

/// The oneVPL session of `config`'s stream on `gpu`, or why it does not decode there (module doc).
pub(crate) fn open(gpu: &Gpu, config: &VideoConfig) -> Result<VplSession, DecodeError> {
    let info = config.info();
    let stream = Stream {
        codec: config.codec(),
        width: info.width,
        height: info.height,
        bit_depth: info.bit_depth,
        full_chroma: matches!(info.chroma, Chroma::Yuv444),
    };
    let (library, index) = load(gpu)?;
    let decode = library.decoder().map_err(|error| runtime::load_error(&error))?;
    VplSession::open_on(library, decode, index, stream, config.decoder_header(), busy_pause)
}

/// What oneVPL on `gpu` plays in 4:4:4, per codec, and the device's name (module doc).
pub(crate) fn full_chroma(gpu: &Gpu) -> Result<(String, FullChroma), DecodeError> {
    let (library, index) = load(gpu)?;
    let decode = library.decoder().map_err(|error| runtime::load_error(&error))?;
    let runtime = runtime::Runtime::start(library, decode, index)?;
    Ok((gpu.name().to_owned(), full_chroma_on(&runtime)))
}

/// [`full_chroma`] on a started runtime.
fn full_chroma_on(runtime: &runtime::Runtime) -> FullChroma {
    let of = |codec: VideoCodec| {
        let plays = |bit_depth| stream::accepts_at_probe(runtime, codec, true, bit_depth);
        let support = match (plays(8), plays(10)) {
            (false, _) => CodecSupport::No,
            (true, false) => CodecSupport::EightBit,
            (true, true) => CodecSupport::TenBit,
        };
        tracing::info!(?codec, ?support, "decode: oneVPL's 4:4:4 answer");
        support
    };
    let [av1, hevc, h264] = EncodeSupport::PREFERENCE;
    FullChroma { av1: of(av1), hevc: of(hevc), h264: of(h264) }
}

/// The runtime of `gpu`'s adapter and the adapter's DXGI index.
fn load(gpu: &Gpu) -> Result<(VplLibrary, u32), DecodeError> {
    let adapter = runtime::adapter_of(gpu)?;
    let library = VplLibrary::load(adapter.device).map_err(|error| {
        tracing::info!(%error, gpu = gpu.name(), "decode: no oneVPL runtime");
        runtime::load_error(&error)
    })?;
    Ok((library, adapter.index))
}
