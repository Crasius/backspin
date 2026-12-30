//! The pattern backend (feature `test-support`; RL015 keeps it out of shipped builds): a session
//! that decodes nothing, so the walkthroughs and the player's tests run hermetic and without a
//! GPU.
//!
//! - **It checks the contract** every backend keeps (`decoder` module doc): the decoder header
//!   before the first sample and after each flush, a keyframe as the first sample after it, and
//!   no gap in the samples between two flushes. A break is a bug of the caller: the send fails
//!   with [`DecodeError::Failed`] and logs it.
//! - **It answers each sample with a picture drawn from its pts** ([`picture`]), so every frame
//!   names its sample: the luma is a ramp offset by the pts, the chroma two flat values of it.
//!   The picture has the clip's size, chroma format and bit depth.
//! - **Its plan** says how it answers: a delay of frames held back until the next sends or the
//!   drain, as a decoder with frames in flight does, a refusal at the open (each
//!   [`DecodeError`]), in place of the old seams that hid a decoder, or a card that is gone for a few
//!   opens.

use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bsp_media::VideoConfig;
use bsp_media::codec::av1::{Chroma, is_sync_sample};
use bsp_media::codec::nal::sample_units;
use bsp_model::clip::VideoCodec;

use crate::decoder::{Decoded, Output, Session, Wanted};
use crate::error::DecodeError;
use crate::gpu::Backend;
use crate::host::HostPicture;

/// How the pattern backend answers (module doc).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Plan {
    /// Frames held in flight: a sample's frame comes out this many sends later, or at the drain.
    pub delay: usize,
    /// The open fails with this.
    pub refusal: Option<DecodeError>,
    /// How many opens still find the card gone.
    pub gone: Option<&'static AtomicUsize>,
    /// Counts the pictures drawn: the wanted frames, each of which a real backend copies.
    pub drawn: Option<&'static AtomicUsize>,
}

/// What Direct3D says of a device its driver took away (`DXGI_ERROR_DEVICE_REMOVED`).
pub(crate) const GONE: DecodeError =
    DecodeError::Failed { backend: Backend::D3d11, call: "CreateVideoDecoder", code: -0x7785_FFFB };

/// A test holds the real adapter (`test_support::hardware`, one at a time).
static HARDWARE: AtomicBool = AtomicBool::new(false);

pub(crate) fn hardware_held() -> bool {
    HARDWARE.load(Ordering::Acquire)
}

pub(crate) fn hold_hardware(held: bool) {
    HARDWARE.store(held, Ordering::Release);
}

/// The picture the pattern backend gives for sample `pts` of a `width` x `height` stream at
/// `bit_depth`, in 4:4:4 when `full_chroma` (module doc): the luma a ramp offset by the pts, each
/// chroma plane flat at a value of it.
pub fn picture(
    width: usize,
    height: usize,
    bit_depth: u8,
    full_chroma: bool,
    pts: i64,
) -> HostPicture {
    let mut picture = HostPicture { width, height, bit_depth, full_chroma, pts, data: Vec::new() };
    // Every row is the same ramp shifted by one sample. Compute each diagonal
    // once, then copy rows and whole runs of the two constant chroma values.
    let bytes = picture.bytes();
    let modulus = 1_u32 << bit_depth.clamp(8, 16);
    let sample = |value: u32| u16::try_from(value % modulus).unwrap_or(0).to_le_bytes();
    let seed = u32::try_from(pts.rem_euclid(1 << 16)).unwrap_or(0);
    let mut ramp = Vec::with_capacity((width + height) * bytes);
    for offset in 0..(width + height).saturating_sub(1) {
        let value = seed.wrapping_mul(7).wrapping_add(u32::try_from(offset).unwrap_or(0));
        ramp.extend_from_slice(&sample(value)[..bytes]);
    }
    let (chroma_width, chroma_height) = picture.chroma_size();
    let plane = chroma_width * chroma_height * bytes;
    let mut data = Vec::with_capacity(width * height * bytes + 2 * plane);
    for y in 0..height {
        data.extend_from_slice(&ramp[y * bytes..(y + width) * bytes]);
    }
    for value in [seed.wrapping_mul(3), seed.wrapping_mul(5).wrapping_add(1)] {
        let start = data.len();
        let end = start + plane;
        data.extend_from_slice(&sample(value)[..bytes.min(plane)]);
        while data.len() < end {
            let count = (data.len() - start).min(end - data.len());
            data.extend_from_within(start..start + count);
        }
    }
    picture.data = data;
    picture
}

/// Whether `sample` of `codec` starts a GOP: an AV1 sync sample, an HEVC IRAP or an H.264 IDR.
fn is_keyframe(codec: VideoCodec, sample: &[u8]) -> bool {
    match codec {
        VideoCodec::Av1 => is_sync_sample(sample).unwrap_or(false),
        VideoCodec::Hevc => sample_units(sample)
            .flatten()
            .any(|nal| nal.first().is_some_and(|&byte| (16..=23).contains(&((byte >> 1) & 0x3f)))),
        VideoCodec::H264 => {
            sample_units(sample).flatten().any(|nal| nal.first().is_some_and(|&b| b & 0x1f == 5))
        }
    }
}

/// One stream on the pattern backend.
pub(crate) struct PatternSession {
    codec: VideoCodec,
    width: usize,
    height: usize,
    bit_depth: u8,
    full_chroma: bool,
    delay: usize,
    drawn: Option<&'static AtomicUsize>,
    /// The decoder header went in since the open or the last flush.
    primed: bool,
    /// The pts of the last sample since the prime.
    last: Option<i64>,
    held: VecDeque<i64>,
}

impl PatternSession {
    pub(crate) fn open(plan: Plan, config: &VideoConfig) -> Result<Self, DecodeError> {
        if let Some(refusal) = plan.refusal {
            return Err(refusal);
        }
        let one_less = |left: usize| left.checked_sub(1);
        if plan.gone.is_some_and(|left| left.try_update(Relaxed, Relaxed, one_less).is_ok()) {
            return Err(GONE);
        }
        let info = config.info();
        let size = |value: u32| usize::try_from(value).unwrap_or(0);
        Ok(Self {
            codec: config.codec(),
            width: size(info.width),
            height: size(info.height),
            bit_depth: info.bit_depth,
            full_chroma: matches!(info.chroma, Chroma::Yuv444),
            delay: plan.delay,
            drawn: plan.drawn,
            primed: false,
            last: None,
            held: VecDeque::new(),
        })
    }

    fn broken(what: &'static str) -> DecodeError {
        tracing::error!(what, "decode: the pattern backend saw the contract broken");
        DecodeError::Failed { backend: Backend::Pattern, call: what, code: 0 }
    }

    /// The frame of `pts`, drawn when it is `wanted` and counted ([`Plan::drawn`]).
    fn output(&self, pts: i64, wanted: Wanted<'_>) -> Result<Output, DecodeError> {
        if !wanted(pts) {
            return Ok(Output::unwanted(pts));
        }
        if let Some(drawn) = self.drawn {
            drawn.fetch_add(1, Ordering::Relaxed);
        }
        self.decoded(pts).map(Output::of)
    }

    fn decoded(&self, pts: i64) -> Result<Decoded, DecodeError> {
        let (width, height) = (self.width, self.height);
        picture(width, height, self.bit_depth, self.full_chroma, pts)
            .into_frame()
            .map(Decoded::Host)
            .ok_or_else(|| Self::broken("a picture of the stream's size"))
    }
}

impl Session for PatternSession {
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError> {
        if header.is_empty() {
            return Err(Self::broken("a decoder header"));
        }
        self.primed = true;
        Ok(())
    }

    fn send(
        &mut self,
        sample: &mut [u8],
        pts: i64,
        _wanted: Wanted<'_>,
    ) -> Result<(), DecodeError> {
        if !self.primed {
            return Err(Self::broken("the decoder header before a sample"));
        }
        match self.last {
            None if !is_keyframe(self.codec, sample) => {
                return Err(Self::broken("a keyframe after the header"));
            }
            Some(last) if pts != last + 1 => return Err(Self::broken("no gap inside a GOP")),
            _ => {}
        }
        self.last = Some(pts);
        self.held.push_back(pts);
        Ok(())
    }

    fn receive(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        if self.held.len() <= self.delay {
            return Ok(None);
        }
        self.drain(wanted)
    }

    fn drain(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        self.held.pop_front().map(|pts| self.output(pts, wanted)).transpose()
    }

    fn flush(&mut self) -> Result<(), DecodeError> {
        self.held.clear();
        self.primed = false;
        self.last = None;
        Ok(())
    }
}
