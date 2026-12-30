//! The backend seam: the public [`Encoder`], a facade over one backend's session, and
//! [`encode_support`], which picks the backend of an adapter and asks it what it encodes.
//!
//! - **The facade.** `Encoder` holds `enum Session` with one variant per backend that has a
//!   session and forwards each call with a `match`: no trait object, no allocation, and a new
//!   backend cannot forget a method. The contract each backend implements is [`Backend`], today's
//!   method list written down once. An `Encoder` is neither `Send` nor `Sync` (its sessions hold
//!   raw pointers): it is created, used and dropped on one thread.
//! - **The backend of an adapter** ([`encode_support`]): the vendor's native SDK and nothing
//!   else: NVENC for NVIDIA, AMF for AMD, oneVPL for Intel, picked
//!   by the adapter's vendor id alone, written into `EncodeSupport::backend` and logged. There
//!   is no choice in the settings and no fallback to another API. The engine copies the backend
//!   into `EncoderConfig::backend`, and [`Encoder::open`] opens exactly that backend; it never
//!   changes at an open or in a running session.
//! - **No encoder.** Another vendor's adapter answers `EncodeError::NoBackend`. A vendor runtime
//!   that is missing or too old answers an `EncodeSupport` without a codec that says why
//!   (`EncodeSupport::native`), so the GPU row can tell the user; the open of that backend then
//!   fails with the runtime's own error (`RuntimeMissing`, `DriverTooOld`), which the engine
//!   reports as no encoder, as for every GPU without one. Any other failure of the query (a
//!   context the driver refuses, a failed `SetHandle`) also answers that backend without a
//!   codec, its error logged: once the vendor named the backend, no failure turns the
//!   answer into another vendor's.
//! - **Sessions.** All three have a session; oneVPL's is \[untested\] on an Intel GPU.
//! - **Completion.** [`CompletionMode`] says how `drain` learns that a frame is done; the
//!   engine's video thread drains with `DrainWait::Never` when the next frame comes, with
//!   `Oldest(period)` instead where the mode is `Timed`, and with `Oldest(period)` for each frame
//!   in flight when no frame follows and before a cut, which every mode answers within its rules.

use bsp_model::clip::VideoCodec;
use bsp_model::control::{EncodeSupport, EncoderBackend, NativeRuntime};
use bsp_model::settings::{RateControl, SharpRegions};
use bsp_model::time::Timestamp;
use bsp_model::units::FrameSize;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

use super::adapter::{self, Adapter};
use super::amf::{self, AmfSession};
use super::nvenc::{self, NvencSession};
use super::vpl::{self, VplSession};
use crate::config::EncoderConfig;
use crate::error::EncodeError;
use crate::packet::{DrainWait, EncodedPacket, InputId, KeyframeRequest, SubmitOutcome};
#[cfg(feature = "test-support")]
use crate::regions::MarkedRegion;

/// How `drain` learns that a frame is finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionMode {
    /// Asynchronous mode: a Win32 event per output slot (NVENC with async encode).
    Events,
    /// Synchronous mode: a non-blocking lock polls, a blocking lock waits (NVENC without).
    Blocking,
    /// The output query waits inside the runtime for at most a bound fixed at open (AMF):
    /// `DrainWait::Oldest` is one query, `DrainWait::Never` hands out nothing, because the
    /// session cannot look without waiting.
    Timed,
    /// The query takes the caller's wait (oneVPL): `DrainWait::Never` is a wait of zero,
    /// `DrainWait::Oldest(span)` a wait of the span.
    Waited,
}

/// How a running session took a new rate control ([`Encoder::set_rate_control`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateChange {
    /// In the stream: the next frame is encoded with the new rate control, without a keyframe.
    InStream,
    /// The session took the change only with its rate control reset, which makes the next frame
    /// a keyframe.
    WithKeyframe,
}

/// The contract of a backend's session (module doc, The facade): what [`Encoder`] forwards,
/// with the same meaning for every backend. The facade validates the config before `open`.
pub(super) trait Backend: Sized {
    fn open(device: &ID3D11Device, config: EncoderConfig) -> Result<Self, EncodeError>;
    fn config(&self) -> &EncoderConfig;
    fn completion_mode(&self) -> CompletionMode;
    fn max_size(&self) -> FrameSize;
    fn set_rate_control(&mut self, rate_control: RateControl) -> Result<RateChange, EncodeError>;
    fn takes_regions(&self) -> bool;
    fn set_regions(&mut self, regions: SharpRegions);
    fn capacity(&self) -> usize;
    fn in_flight(&self) -> usize;
    fn input_busy(&self, input: InputId) -> bool;
    fn register(&mut self, texture: &ID3D11Texture2D) -> Result<InputId, EncodeError>;
    fn submit(
        &mut self,
        input: InputId,
        pts: Timestamp,
        keyframe: KeyframeRequest,
    ) -> Result<SubmitOutcome, EncodeError>;
    fn drain(
        &mut self,
        wait: DrainWait,
        f: impl FnMut(EncodedPacket<'_>),
    ) -> Result<usize, EncodeError>;
    fn finish(self, f: impl FnMut(EncodedPacket<'_>)) -> Result<usize, EncodeError>;
    fn abandon(self);
    fn sequence_header(&self) -> Result<Vec<u8>, EncodeError>;
}

/// The session of the backend an encoder opened (module doc, The facade).
enum Session {
    Nvenc(NvencSession),
    Amf(AmfSession),
    Vpl(VplSession),
}

/// Forwards one call to the session of whichever backend runs.
macro_rules! forward {
    ($session:expr, $s:ident => $call:expr) => {
        match $session {
            Session::Nvenc($s) => $call,
            Session::Amf($s) => $call,
            Session::Vpl($s) => $call,
        }
    };
}

/// The backend of `adapter` (module doc): its vendor's native SDK, `None` for another vendor.
fn automatic(adapter: &Adapter) -> Option<EncoderBackend> {
    match adapter.vendor {
        adapter::NVIDIA => Some(EncoderBackend::Nvenc),
        adapter::AMD => Some(EncoderBackend::Amf),
        adapter::INTEL => Some(EncoderBackend::Vpl),
        _ => None,
    }
}

/// The backend of `device`'s GPU by its vendor alone, for a caller that opens one codec and hears
/// from the open whether the GPU has it: [`encode_support`] opens a session of its own for its
/// answer, which costs as much as the encoder's.
pub fn backend_of(device: &ID3D11Device) -> Result<EncoderBackend, EncodeError> {
    let adapter = Adapter::of(device)?;
    automatic(&adapter).ok_or(EncodeError::NoBackend { vendor: adapter.vendor })
}

/// The codecs the GPU of `device` encodes, through its vendor's backend (module doc). The answer
/// names the backend; a runtime that is missing or too old answers no codec and says so in
/// `EncodeSupport::native`. Another vendor is `EncodeError::NoBackend`.
pub fn encode_support(device: &ID3D11Device) -> Result<EncodeSupport, EncodeError> {
    let adapter = Adapter::of(device)?;
    let Some(backend) = automatic(&adapter) else {
        return Err(EncodeError::NoBackend { vendor: adapter.vendor });
    };
    tracing::info!(
        "adapter {:#x} (vendor {:#06x}, device {:#06x}, DXGI index {}) records through {}",
        adapter.luid,
        adapter.vendor,
        adapter.device,
        adapter.index,
        backend.label()
    );
    let asked = match backend {
        EncoderBackend::Nvenc => nvenc::support(device),
        EncoderBackend::Amf => amf::support(device),
        EncoderBackend::Vpl => vpl::support(device, adapter.index, adapter.device),
    };
    Ok(answered(backend, asked, adapter.luid))
}

/// The step of the widths `backend` codes `codec` in without padding: 8 for AV1 on AMF
/// (`amf::setup`, AV1's picture size), else any even width.
pub const fn width_step(backend: EncoderBackend, codec: VideoCodec) -> u32 {
    match (backend, codec) {
        (EncoderBackend::Amf, VideoCodec::Av1) => amf::AV1_STEP[0],
        _ => 2,
    }
}

/// The support of an adapter whose backend is known (module doc, No encoder): the backend's own
/// answer, or on any failure of its query an answer of that backend without a codec, so the open
/// of that backend fails with its own error and no other backend stands in.
fn answered(
    backend: EncoderBackend,
    asked: Result<EncodeSupport, EncodeError>,
    luid: u64,
) -> EncodeSupport {
    let error = match asked {
        Ok(support) => return support,
        Err(error) => error,
    };
    let native = match error {
        EncodeError::RuntimeMissing { .. } | EncodeError::EntryPointMissing { .. } => {
            NativeRuntime::Missing
        }
        EncodeError::DriverTooOld { .. } => NativeRuntime::TooOld,
        _ => NativeRuntime::Used,
    };
    tracing::warn!("adapter {luid:#x} records nothing through {}: {error:?}", backend.label());
    EncodeSupport { backend, native, regions: false, ..EncodeSupport::default() }
}

/// A hardware encoder on one D3D11 device, through the backend its config names (module doc).
///
/// - Zero copy: a texture is registered once (`register`) and read in place by the encoder.
/// - Back-pressure: `submit` answers `Busy` when every output slot is in flight or the encoder
///   reports itself busy; the caller drops its oldest frame (PL-02).
/// - Steady state allocates nothing: submit and drain are allocation free (PL-03).
pub struct Encoder {
    session: Session,
}

impl Encoder {
    /// Opens a session of `config.backend` on `device` for `config`; checks the codec, the size
    /// and (for P010) 10-bit support first, each with its own error.
    pub fn open(device: &ID3D11Device, config: EncoderConfig) -> Result<Self, EncodeError> {
        config.validate()?;
        let session = match config.backend {
            EncoderBackend::Nvenc => Session::Nvenc(NvencSession::open(device, config)?),
            EncoderBackend::Amf => Session::Amf(AmfSession::open(device, config)?),
            EncoderBackend::Vpl => Session::Vpl(VplSession::open(device, config)?),
        };
        Ok(Self { session })
    }

    /// [`Encoder::open`] of an NVENC session with a preset of the caller's choice, open for the
    /// measurement of others than the recorder's (`tests/nvenc_gpu/variants_measure.rs`).
    #[cfg(feature = "test-support")]
    pub fn open_nvenc(
        device: &ID3D11Device,
        config: EncoderConfig,
        choice: nvenc::NvencChoice,
    ) -> Result<Self, EncodeError> {
        config.validate()?;
        Ok(Self { session: Session::Nvenc(NvencSession::open_as(device, config, choice)?) })
    }

    pub fn config(&self) -> &EncoderConfig {
        forward!(&self.session, s => s.config())
    }

    /// The backend of the running session.
    pub fn backend(&self) -> EncoderBackend {
        self.config().backend
    }

    pub fn completion_mode(&self) -> CompletionMode {
        forward!(&self.session, s => s.completion_mode())
    }

    /// The largest frame this GPU encodes in the session's codec, for a caller that reopens at a
    /// larger size.
    pub fn max_size(&self) -> FrameSize {
        forward!(&self.session, s => s.max_size())
    }

    /// Changes the rate control of the running session: a new bitrate, a new quality level or
    /// the switch between the two. The frames in flight and every later frame stay in one
    /// stream with the sequence header or parameter sets of the open. A change the session
    /// cannot take is `EncodeError::RateChangeNeedsReopen`, and the session goes on with the rate
    /// control it had: only a new session gets the new one.
    pub fn set_rate_control(
        &mut self,
        rate_control: RateControl,
    ) -> Result<RateChange, EncodeError> {
        EncoderConfig { rate_control, ..*self.config() }.validate()?;
        forward!(&mut self.session, s => s.set_rate_control(rate_control))
    }

    /// Whether the session takes the regions, so they have an effect. `false` for a codec or GPU
    /// whose encoder has no region input; the session then records evenly.
    pub fn takes_regions(&self) -> bool {
        forward!(&self.session, s => s.takes_regions())
    }

    /// Makes `regions` the sharper regions from the next frame on. Nothing is allocated, and
    /// no frame, packet or header of the stream is touched.
    pub fn set_regions(&mut self, regions: SharpRegions) {
        forward!(&mut self.session, s => s.set_regions(regions));
    }

    /// Writes rectangles with values of the caller's choice into the session's region map: what
    /// [`Encoder::set_regions`] does with the backend's steps, open for a measurement of other
    /// ones. The config's regions stay as they are.
    #[cfg(feature = "test-support")]
    pub fn set_qp_regions(&mut self, regions: impl Iterator<Item = MarkedRegion>) {
        forward!(&mut self.session, s => s.set_marked(regions));
    }

    /// Output slots, the most frames in flight.
    pub fn capacity(&self) -> usize {
        forward!(&self.session, s => s.capacity())
    }

    /// Frames submitted whose packets `drain` has not handed out yet.
    pub fn in_flight(&self) -> usize {
        forward!(&self.session, s => s.in_flight())
    }

    /// Whether the encoder may still read `input`; the caller must not write it until this is
    /// false.
    pub fn input_busy(&self, input: InputId) -> bool {
        forward!(&self.session, s => s.input_busy(input))
    }

    /// Registers `texture` as an input. It must be a single-sample, single-mip 2D texture of the
    /// encoder's size and format (`DXGI_FORMAT_NV12`, `_P010` or `_AYUV`) on the encoder's
    /// device. The encoder keeps a reference until it is dropped.
    pub fn register(&mut self, texture: &ID3D11Texture2D) -> Result<InputId, EncodeError> {
        forward!(&mut self.session, s => s.register(texture))
    }

    /// Submits a frame of `input` captured at `pts`. `Busy` leaves the frame with the caller.
    /// The texture must hold the finished frame on the device's immediate context.
    pub fn submit(
        &mut self,
        input: InputId,
        pts: Timestamp,
        keyframe: KeyframeRequest,
    ) -> Result<SubmitOutcome, EncodeError> {
        forward!(&mut self.session, s => s.submit(input, pts, keyframe))
    }

    /// Hands every finished packet to `f` in submit order and returns how many. `wait` bounds how
    /// long it blocks for the oldest frame in flight; packets after it are taken only if done.
    pub fn drain(
        &mut self,
        wait: DrainWait,
        f: impl FnMut(EncodedPacket<'_>),
    ) -> Result<usize, EncodeError> {
        forward!(&mut self.session, s => s.drain(wait, f))
    }

    /// Ends the stream: flushes the encoder, hands every remaining packet to `f` and closes the
    /// session. Returns the number of packets handed out.
    pub fn finish(self, f: impl FnMut(EncodedPacket<'_>)) -> Result<usize, EncodeError> {
        forward!(self.session, s => s.finish(f))
    }

    /// Closes the session without the end-of-stream flush and drops the frames in flight: for a
    /// device the driver removed, where the flush can only fail, after a wait. The resources are
    /// released as on drop.
    pub fn abandon(self) {
        forward!(self.session, s => s.abandon());
    }

    /// What a decoder of the session's stream starts with, for the MP4 sample entry: the AV1
    /// sequence header OBU, whole (`av1C`), or the parameter sets of HEVC (`hvcC`: video,
    /// sequence, picture) or H.264 (`avcC`: sequence, picture) as an Annex B byte stream.
    /// Keyframes repeat it in band. Call it on the thread that opened the encoder (NVENC's
    /// requirement for this query).
    pub fn sequence_header(&self) -> Result<Vec<u8>, EncodeError> {
        forward!(&self.session, s => s.sequence_header())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: a failed query on an AMD or Intel GPU answered NVENC's
    /// default, so the recorder opened NVENC on a Radeon or an Intel GPU.
    #[test]
    fn a_failed_query_keeps_the_vendors_backend() {
        let refused = || EncodeError::Backend {
            backend: EncoderBackend::Amf,
            call: "AMFContext::InitDX11",
            status: crate::error::BackendStatus { code: 1, name: "AMF_FAIL" },
            detail: String::from("the GPU"),
        };
        let too_old =
            || EncodeError::DriverTooOld { backend: EncoderBackend::Vpl, detail: String::new() };
        for (backend, asked, native) in [
            (EncoderBackend::Amf, refused(), NativeRuntime::Used),
            (EncoderBackend::Vpl, refused(), NativeRuntime::Used),
            (EncoderBackend::Vpl, too_old(), NativeRuntime::TooOld),
        ] {
            let support = answered(backend, Err(asked), 1);
            assert_eq!((support.backend, support.native), (backend, native), "{backend:?}");
            assert_eq!(support.offered().next(), None, "{backend:?}: no codec");
        }
        let amf = EncodeSupport { backend: EncoderBackend::Amf, ..EncodeSupport::default() };
        assert_eq!(answered(EncoderBackend::Amf, Ok(amf), 1), amf);
    }
}
