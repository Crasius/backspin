//! [`Decoder`]: one stream on its GPU's backend, behind one interface for every vendor.
//!
//! - **The contract** each backend keeps, and the caller with it: after the open and after each
//!   flush, [`Decoder::prime`] (the stream's decoder header: AV1's config OBUs, the parameter
//!   sets of HEVC and H.264), then a keyframe, then the samples in decode order without a gap,
//!   one MP4 sample per [`Decoder::send`] with the pts it comes out with. The pattern backend
//!   checks this contract (`pattern`).
//! - **Frames** come out by pts: [`Decoder::receive`] without waiting, [`Decoder::drain`] the
//!   frames still in flight. NVDEC hands a sample's frame out when its send returns (no display
//!   delay), AMF and oneVPL may hold a few.
//! - **Asked before it is copied** ([`Wanted`]). Every frame of a GOP is decoded, since the later
//!   ones refer to it, but only a wanted one leaves the decoder: mapping a frame, copying it and
//!   above all reading it back into system memory cost more than its decode. The question is put
//!   as the frame comes out, not as its sample goes in, because a job of the player that takes
//!   over from another wants frames the other did not. An unwanted frame still comes out as an
//!   [`Output`] without a picture, so a seek and a drain count on exactly.
//! - **Where a frame lies** ([`Decoded`]): NVDEC's in video memory, which the player's renderer
//!   takes without a copy through the GL interop (`GlInterop`); AMF's and oneVPL's, and the
//!   pattern backend's, in system memory.
//! - **Several samples at each wake.** A caller that plays sends a few and then sleeps: at 1440p144 the
//!   decoder of [`Decoder::on`] takes 156 million cycles a second with one frame at each
//!   wake, 88 with four, and eight save nothing more (measured on an RTX 5090; `tests/decode/measure`).
//! - **The backend** is a private session per vendor with a `match` per call, as bsp-encode's
//!   encoders: no trait object, no generic leaks out.

use std::sync::Arc;

use bsp_gpu::{GpuDevice, PictureLease};
use bsp_media::{Frame, VideoConfig};

use crate::error::DecodeError;
use crate::gpu::{Backend, Gpu};
use crate::host::HostPicture;
use crate::platform::{amf, d3d11, nvdec, vpl};

/// Whether the frame of the sample sent with a pts is wanted (module doc, Asked before it is
/// copied).
pub type Wanted<'a> = &'a dyn Fn(i64) -> bool;

/// Every frame is wanted.
pub const EVERY: Wanted<'static> = &|_| true;

/// What every backend's session does (module doc, The contract).
pub(crate) trait Session {
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError>;
    /// One MP4 sample; a backend whose parser reads Annex B turns it into that in place. It asks
    /// `wanted` about the frames it has to take out for the sample to go in.
    fn send(&mut self, sample: &mut [u8], pts: i64, wanted: Wanted<'_>) -> Result<(), DecodeError>;
    fn receive(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError>;
    fn drain(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError>;
    fn flush(&mut self) -> Result<(), DecodeError>;
}

/// One frame that came out of the decoder.
pub struct Output {
    /// The pts its sample was sent with.
    pub pts: i64,
    /// `None` for a frame that was not wanted (module doc, Asked before it is copied).
    pub frame: Option<Decoded>,
}

impl Output {
    /// The wanted frame in system memory ([`Decoded::into_host`]).
    pub fn into_host(self) -> Result<Option<Frame>, DecodeError> {
        self.frame.map(Decoded::into_host).transpose()
    }

    pub(crate) fn of(frame: Decoded) -> Self {
        Self { pts: frame.pts(), frame: Some(frame) }
    }

    pub(crate) fn unwanted(pts: i64) -> Self {
        Self { pts, frame: None }
    }
}

/// A decoded frame and where it lies (module doc).
pub enum Decoded {
    /// In video memory, with the pts its sample was sent with.
    Video { pts: i64, frame: nvdec::GpuFrame },
    /// In a D3D11 texture of the device its decoder runs on ([`Decoder::on`]).
    Texture { pts: i64, picture: PictureLease },
    /// In system memory.
    Host(Frame),
}

impl Decoded {
    pub fn pts(&self) -> i64 {
        match self {
            Self::Video { pts, .. } | Self::Texture { pts, .. } => *pts,
            Self::Host(frame) => frame.pts(),
        }
    }

    /// The frame in system memory: a frame in video memory is copied down and waited for.
    pub fn into_host(self) -> Result<Frame, DecodeError> {
        match self {
            Self::Host(frame) => Ok(frame),
            Self::Video { pts, frame } => planes(Backend::Nvdec, frame.download(pts)?),
            Self::Texture { pts, picture } => {
                planes(Backend::D3d11, d3d11::download(&picture, pts)?)
            }
        }
    }
}

fn planes(backend: Backend, picture: HostPicture) -> Result<Frame, DecodeError> {
    let missing = DecodeError::Failed { backend, call: "the frame's planes", code: 0 };
    picture.into_frame().ok_or(missing)
}

enum Sessions {
    D3d11(d3d11::D3d11Session),
    Nvdec(nvdec::NvdecSession),
    Amf(amf::AmfSession),
    Vpl(vpl::VplSession),
    #[cfg(any(test, feature = "test-support"))]
    Pattern(crate::pattern::PatternSession),
}

/// One stream on its GPU's decoder (module doc).
pub struct Decoder {
    session: Sessions,
    header: Vec<u8>,
}

impl Decoder {
    /// The decoder of `config`'s stream on `gpu`, with room for `frames` frames held at once
    /// (NVDEC's pool in video memory), or why `gpu` does not decode it. The caller primes it.
    pub fn open(gpu: &Gpu, config: &VideoConfig, frames: usize) -> Result<Self, DecodeError> {
        let session = match gpu.backend() {
            Backend::Nvdec => Sessions::Nvdec(nvdec::NvdecSession::open(gpu, config, frames)?),
            Backend::Amf => Sessions::Amf(amf::open(gpu, config)?),
            Backend::Vpl => Sessions::Vpl(vpl::open(gpu, config)?),
            Backend::D3d11 => return Err(DecodeError::NoAdapter),
            #[cfg(any(test, feature = "test-support"))]
            Backend::Pattern => {
                Sessions::Pattern(crate::pattern::PatternSession::open(*gpu.plan(), config)?)
            }
        };
        Ok(Self { session, header: config.decoder_header().to_vec() })
    }

    /// A decoder on `gpu` whose frames are textures ([`Decoder::on`]); the pattern backend's draws them
    /// in memory.
    pub fn textures(gpu: &Gpu, config: &VideoConfig, frames: usize) -> Result<Self, DecodeError> {
        #[cfg(any(test, feature = "test-support"))]
        if gpu.backend() == Backend::Pattern {
            return Self::open(gpu, config, frames);
        }
        Self::on(&gpu.device()?, config, frames)
    }

    /// The decoder of `config`'s stream on `device`, whatever card it is: its frames are textures of
    /// that device ([`Decoded::Texture`]), with room for `frames` of them held at once.
    pub fn on(
        device: &Arc<GpuDevice>,
        config: &VideoConfig,
        frames: usize,
    ) -> Result<Self, DecodeError> {
        let session = d3d11::D3d11Session::open(device, config, frames)?;
        Ok(Self { session: Sessions::D3d11(session), header: config.decoder_header().to_vec() })
    }

    /// Whether the driver took the decoder's device away: nothing it is sent decodes any more, and
    /// another decoder may.
    pub fn is_lost(&self) -> bool {
        match &self.session {
            Sessions::D3d11(session) => session.is_lost(),
            _ => false,
        }
    }

    fn session(&mut self) -> &mut dyn Session {
        match &mut self.session {
            Sessions::D3d11(session) => session,
            Sessions::Nvdec(session) => session,
            Sessions::Amf(session) => session,
            Sessions::Vpl(session) => session,
            #[cfg(any(test, feature = "test-support"))]
            Sessions::Pattern(session) => session,
        }
    }

    /// Sends the stream's decoder header: after the open and after each flush.
    pub fn prime(&mut self) -> Result<(), DecodeError> {
        let header = std::mem::take(&mut self.header);
        let primed = self.session().prime(&header);
        self.header = header;
        primed
    }

    /// Sends one MP4 sample whose frame comes out with `pts`. The sample may be left as the
    /// byte stream the backend read (Annex B for NVDEC's HEVC and H.264). `wanted` is asked about
    /// the frames that have to leave the decoder for the sample to go in.
    pub fn send(
        &mut self,
        sample: &mut [u8],
        pts: i64,
        wanted: Wanted<'_>,
    ) -> Result<(), DecodeError> {
        self.session().send(sample, pts, wanted)
    }

    /// A frame that is ready, without waiting; with its picture when it is `wanted`.
    pub fn receive(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        self.session().receive(wanted)
    }

    /// The next frame in flight, waiting for it, with its picture when it is `wanted`; `None`
    /// once none is left.
    pub fn drain(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        self.session().drain(wanted)
    }

    /// Forgets the frames in flight; the next send follows a [`Decoder::prime`] and starts at a
    /// keyframe.
    pub fn flush(&mut self) -> Result<(), DecodeError> {
        self.session().flush()
    }
}
