//! [`Decoder`]: one stream on a graphics card.
//!
//! - **The contract** the caller keeps: after the open and after each
//!   flush, [`Decoder::prime`] (the stream's decoder header: AV1's config OBUs, the parameter
//!   sets of HEVC and H.264), then a keyframe, then the samples in decode order without a gap,
//!   one MP4 sample per [`Decoder::send`] with the pts it comes out with. The pattern backend
//!   checks this contract (`pattern`).
//! - **Frames** come out by pts: [`Decoder::receive`] without waiting, [`Decoder::drain`] the
//!   frames still in flight.
//! - **Asked before it is copied** ([`Wanted`]). Every frame of a GOP is decoded, since the later
//!   ones refer to it, but only a wanted one leaves the decoder, as a copy on the card. An unwanted frame still comes out as an
//!   [`Output`] without a picture, so a seek and a drain count on exactly.
//! - **Where a frame lies** ([`Decoded`]): in a D3D11 texture of the device its decoder runs on; the
//!   pattern backend's in system memory.
//! - **Several samples at each wake.** A caller that plays sends a few and then sleeps: at 1440p144 the
//!   decoder takes 156 million cycles a second with one frame at each
//!   wake, 88 with four, and eight save nothing more (measured on an RTX 5090; `tests/decode/measure`).

use std::sync::Arc;

use bsp_gpu::{GpuDevice, PictureLease};
use bsp_media::{Frame, VideoConfig};

use crate::error::DecodeError;
use crate::gpu::Gpu;
use crate::host::HostPicture;
use crate::platform::d3d11;

/// Whether the frame of the sample sent with a pts is wanted (module doc, Asked before it is
/// copied).
pub type Wanted<'a> = &'a dyn Fn(i64) -> bool;

/// Every frame is wanted.
pub const EVERY: Wanted<'static> = &|_| true;

/// What the card's session does, and the pattern backend's in its place (module doc, The contract).
pub(crate) trait Session {
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError>;
    /// One MP4 sample. It asks `wanted` about the frames it has to take out for the sample to go in.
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
    /// In a texture of the device its decoder runs on, with the pts its sample was sent with.
    Texture { pts: i64, picture: PictureLease },
    /// In system memory.
    Host(Frame),
}

impl Decoded {
    pub fn pts(&self) -> i64 {
        match self {
            Self::Texture { pts, .. } => *pts,
            Self::Host(frame) => frame.pts(),
        }
    }

    /// The frame in system memory: one on the card is copied down and waited for.
    pub fn into_host(self) -> Result<Frame, DecodeError> {
        match self {
            Self::Host(frame) => Ok(frame),
            Self::Texture { pts, picture } => planes(d3d11::download(&picture, pts)?),
        }
    }
}

fn planes(picture: HostPicture) -> Result<Frame, DecodeError> {
    let missing = DecodeError::Failed { call: "the frame's planes", code: 0 };
    picture.into_frame().ok_or(missing)
}

enum Sessions {
    D3d11(d3d11::D3d11Session),
    #[cfg(any(test, feature = "test-support"))]
    Pattern(crate::pattern::PatternSession),
}

/// One stream on a graphics card (module doc).
pub struct Decoder {
    session: Sessions,
    header: Vec<u8>,
}

impl Decoder {
    /// The decoder of `config`'s stream on the process's device on `gpu` ([`Self::on`]).
    pub fn open(gpu: &Gpu, config: &VideoConfig, frames: usize) -> Result<Self, DecodeError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(plan) = gpu.plan() {
            let session = Sessions::Pattern(crate::pattern::PatternSession::open(*plan, config)?);
            return Ok(Self { session, header: config.decoder_header().to_vec() });
        }
        Self::on(&gpu.device()?, config, frames)
    }

    /// The decoder of `config`'s stream on `device`, whatever card it is, or why that card does not
    /// decode it. Its frames are textures of that device, with room for `frames` of them held at once.
    /// The caller primes it.
    pub fn on(
        device: &Arc<GpuDevice>,
        config: &VideoConfig,
        frames: usize,
    ) -> Result<Self, DecodeError> {
        let session = d3d11::D3d11Session::open(device, config, frames)?;
        Ok(Self { session: Sessions::D3d11(session), header: config.decoder_header().to_vec() })
    }

    fn session(&mut self) -> &mut dyn Session {
        match &mut self.session {
            Sessions::D3d11(session) => session,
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

    /// Sends one MP4 sample whose frame comes out with `pts`. `wanted` is asked about the frames that
    /// have to leave the decoder for the sample to go in.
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
