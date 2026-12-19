//! Video decode on AMD GPUs: AMF's decoder component in the driver's `amfrt64.dll`, on a D3D11
//! device of the adapter the process decodes on, every frame read back into host memory.
//!
//! - **What it does.** [`AmfSession`] takes one MP4 sample at a time and gives each frame as
//!   planes in system memory (`Decoded::Host`): AMF's `Convert(AMF_MEMORY_HOST)` copies the
//!   finished picture down, `picture` lays it out as the seam's `HostPicture`. The decode is the
//!   GPU's; nothing decodes on the CPU, and a decoder the runtime reports as anything but the
//!   video engine (`AMF_ACCEL_HARDWARE`) is refused like a missing codec.
//! - **The open** (`runtime`): bsp-sdk's loader, a device made with `GpuDevice::on` on the
//!   adapter (the app's GPU class stays untouched), a context, the codec's component; its caps
//!   decide ([`Caps`]); a status that says the decoder does not take the stream is a refusal.
//! - **The contract** on an asynchronous component (`session`): the decoder header in front of
//!   the first sample after a prime, back pressure, the drain, the flush.
//! - **Declarations.** bsp-sdk holds the runtime (loader, factory, variants, result names) and
//!   the vendored headers; `sys` declares what only the decoder calls, checked against the
//!   headers by `layout_tests`. bsp-sdk's object wrappers keep their pointers private and lack the
//!   decoder's slots, so `objects` holds the decoder's own.
//!
//! Placement: a `platform/` module, because raw pointers stay in `platform/` (RS-DONT-03,
//! RL007).

mod objects;
mod picture;
mod runtime;
mod session;
mod sys;

#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod measure_tests;

use bsp_media::VideoConfig;
use bsp_model::control::FullChroma;
use bsp_sdk::amf::amf_sys::AmfResult;

use crate::error::{DecodeError, Refusal};
use crate::gpu::{Backend, Gpu};
use crate::platform::nvdec::Stream;

/// The AMF session the seam's `Decoder` drives.
pub(crate) type AmfSession = session::AmfSession<runtime::Runtime>;

/// The AMF session for `config`'s stream on `gpu`, or why the GPU does not decode it.
pub(crate) fn open(gpu: &Gpu, config: &VideoConfig) -> Result<AmfSession, DecodeError> {
    let (runtime, codec) = runtime::open(gpu, config)?;
    Ok(session::AmfSession::new(runtime, codec))
}

/// What AMF's decoder on `gpu` plays in 4:4:4, per codec, and the device's name.
pub(crate) fn full_chroma(gpu: &Gpu) -> Result<(String, FullChroma), DecodeError> {
    runtime::full_chroma(gpu)
}

/// A failed AMF call as the seam's error.
pub(crate) fn failed(call: &'static str, status: AmfResult) -> DecodeError {
    DecodeError::Failed { backend: Backend::Amf, call, code: i64::from(status) }
}

/// What a codec's decoder component reports of itself (`AMFCaps`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Caps {
    /// It runs on the GPU's video engine (`AMF_ACCEL_HARDWARE`).
    pub hardware: bool,
    /// The smallest and largest picture width and height it takes (the input caps).
    pub width: [i32; 2],
    pub height: [i32; 2],
    /// The surface formats it decodes into (the output caps).
    pub outputs: Vec<i32>,
}

impl Caps {
    /// What a stream asks beyond plain 8-bit 4:2:0, which is what a decoder lacks first.
    pub(crate) const fn beyond(stream: &Stream) -> Refusal {
        if stream.full_chroma {
            Refusal::FullChroma
        } else if stream.bit_depth > 8 {
            Refusal::BitDepth
        } else {
            Refusal::Codec
        }
    }

    /// Why the decoder cannot take `stream` decoded into `format`, or `None` when it can.
    pub(crate) fn refusal(&self, stream: &Stream, format: i32) -> Option<Refusal> {
        let inside = |value: u32, [min, max]: [i32; 2]| {
            i64::from(value) >= i64::from(min) && i64::from(value) <= i64::from(max)
        };
        if !self.hardware {
            Some(Refusal::Codec)
        } else if !self.outputs.contains(&format) {
            Some(Self::beyond(stream))
        } else if !inside(stream.width, self.width) || !inside(stream.height, self.height) {
            Some(Refusal::Size)
        } else {
            None
        }
    }
}
