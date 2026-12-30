//! [`Decoder`]: one stream on a graphics card.
//!
//! - **The contract** the caller keeps: after the open and after each
//!   flush, [`Decoder::prime`] (the stream's decoder header: AV1's config OBUs, the parameter
//!   sets of HEVC and H.264), then a keyframe ([`bsp_media::Mp4File::read_start`]), then the frames in
//!   the order shown without a gap ([`bsp_media::Mp4File::read_frame`]). The pattern backend checks this
//!   contract (`pattern`).
//! - **Each frame comes with its send**: nothing is ever in flight. The picture that comes is that
//!   frame's own, or the send fails (`crate::stream`).
//! - **Only a wanted frame is copied.** Every frame of a GOP is decoded, since the later ones refer to
//!   it, but only one that is wanted leaves the decoder, as a copy on the card.
//! - **Where a frame lies** ([`Decoded`]): in a D3D11 texture of the device its decoder runs on; the
//!   pattern backend's in system memory.
//! - **Several samples at each wake.** A caller that plays sends a few and then sleeps: at 1440p144 the
//!   decoder takes 156 million cycles a second with one frame at each
//!   wake, 88 with four, and eight save nothing more (measured on an RTX 5090; `tests/decode/measure`).

use std::sync::Arc;

use bsp_gpu::{GpuDevice, PictureLease};
use bsp_media::{Frame, FrameData, VideoConfig};

use crate::error::DecodeError;
use crate::gpu::Gpu;
use crate::host::HostPicture;
use crate::platform::d3d11;

/// What a decoder keeps pictures for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// The frames that came out and are held at once.
    pub held: usize,
    /// Whether the file stores the frames in another order than they are shown in
    /// (`bsp_media::Track::is_reordered`). Only then does a picture wait for others behind it.
    pub is_reordered: bool,
}

/// What the card's session does, and the pattern backend's in its place (module doc, The contract).
pub(crate) trait Session {
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError>;
    fn send(&mut self, data: &FrameData, is_wanted: bool) -> Result<Option<Decoded>, DecodeError>;
    fn flush(&mut self);
}

/// A decoded frame and where it lies (module doc). Its pts is its place among the track's samples.
pub enum Decoded {
    /// In a texture of the device its decoder runs on.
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
    pub fn open(gpu: &Gpu, config: &VideoConfig, room: Room) -> Result<Self, DecodeError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(plan) = gpu.plan() {
            let session = Sessions::Pattern(crate::pattern::PatternSession::open(*plan, config)?);
            return Ok(Self { session, header: config.decoder_header().to_vec() });
        }
        Self::on(&gpu.device()?, config, room)
    }

    /// The decoder of `config`'s stream on `device`, whatever card it is, or why that card does not
    /// decode it. Its frames are textures of that device. The caller primes it.
    pub fn on(
        device: &Arc<GpuDevice>,
        config: &VideoConfig,
        room: Room,
    ) -> Result<Self, DecodeError> {
        let session = d3d11::D3d11Session::open(device, config, room)?;
        Ok(Self { session: Sessions::D3d11(session), header: config.decoder_header().to_vec() })
    }

    /// Whether the driver took the decoder's device away: nothing it is sent decodes any more, and
    /// another decoder may.
    pub fn is_lost(&self) -> bool {
        match &self.session {
            Sessions::D3d11(session) => session.is_lost(),
            #[cfg(any(test, feature = "test-support"))]
            Sessions::Pattern(_) => false,
        }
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

    /// Decodes the frame of `data` and gives its picture when it `is_wanted`.
    pub fn send(
        &mut self,
        data: &FrameData,
        is_wanted: bool,
    ) -> Result<Option<Decoded>, DecodeError> {
        self.session().send(data, is_wanted)
    }

    /// Forgets the frames before; the next send follows a [`Decoder::prime`] and starts at a keyframe.
    pub fn flush(&mut self) {
        self.session().flush();
    }
}
