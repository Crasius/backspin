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
//! - **Where a frame lies** ([`Decoded`]): NVDEC's in video memory, which the player's renderer
//!   takes without a copy through the GL interop (`GlInterop`); AMF's and oneVPL's, and the
//!   pattern backend's, in system memory.
//! - **The backend** is a private session per vendor with a `match` per call, as bsp-encode's
//!   encoders: no trait object, no generic leaks out.

use bsp_media::{Frame, VideoConfig};

use crate::error::DecodeError;
use crate::gpu::{Backend, Gpu};
use crate::platform::{amf, nvdec, vpl};

/// What every backend's session does (module doc, The contract).
pub(crate) trait Session {
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError>;
    /// One MP4 sample; a backend whose parser reads Annex B turns it into that in place.
    fn send(&mut self, sample: &mut [u8], pts: i64) -> Result<(), DecodeError>;
    fn receive(&mut self) -> Result<Option<Decoded>, DecodeError>;
    fn drain(&mut self) -> Result<Option<Decoded>, DecodeError>;
    fn flush(&mut self) -> Result<(), DecodeError>;
}

/// A decoded frame and where it lies (module doc).
pub enum Decoded {
    /// In video memory, with the pts its sample was sent with.
    Video { pts: i64, frame: nvdec::GpuFrame },
    /// In system memory.
    Host(Frame),
}

impl Decoded {
    pub fn pts(&self) -> i64 {
        match self {
            Self::Video { pts, .. } => *pts,
            Self::Host(frame) => frame.pts(),
        }
    }

    /// The frame in system memory: a frame in video memory is copied down and waited for.
    pub fn into_host(self) -> Result<Frame, DecodeError> {
        match self {
            Self::Host(frame) => Ok(frame),
            Self::Video { pts, frame } => {
                frame.download(pts)?.into_frame().ok_or(DecodeError::Failed {
                    backend: Backend::Nvdec,
                    call: "the frame's planes",
                    code: 0,
                })
            }
        }
    }
}

enum Sessions {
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
            #[cfg(any(test, feature = "test-support"))]
            Backend::Pattern => {
                Sessions::Pattern(crate::pattern::PatternSession::open(*gpu.plan(), config)?)
            }
        };
        Ok(Self { session, header: config.decoder_header().to_vec() })
    }

    fn session(&mut self) -> &mut dyn Session {
        match &mut self.session {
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
    /// byte stream the backend read (Annex B for NVDEC's HEVC and H.264).
    pub fn send(&mut self, sample: &mut [u8], pts: i64) -> Result<(), DecodeError> {
        self.session().send(sample, pts)
    }

    /// A frame that is ready, without waiting.
    pub fn receive(&mut self) -> Result<Option<Decoded>, DecodeError> {
        self.session().receive()
    }

    /// The next frame in flight, waiting for it; `None` once none is left.
    pub fn drain(&mut self) -> Result<Option<Decoded>, DecodeError> {
        self.session().drain()
    }

    /// Forgets the frames in flight; the next send follows a [`Decoder::prime`] and starts at a
    /// keyframe.
    pub fn flush(&mut self) -> Result<(), DecodeError> {
        self.session().flush()
    }
}
