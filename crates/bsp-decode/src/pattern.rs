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
//!   The picture has the clip's size, chroma format and bit depth. For pictures that people look at a
//!   test puts a [`Scene`] in the pattern's place.
//! - **Its plan** says how it answers: with a refusal at the open (each [`DecodeError`]), a card that
//!   is gone for a few opens, or a failure at the frames a test names.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{PoisonError, RwLock};

use bsp_media::codec::av1::{Chroma, is_sync_sample};
use bsp_media::codec::nal::sample_units;
use bsp_media::{FrameData, VideoConfig};
use bsp_model::clip::VideoCodec;

use crate::decoder::{Decoded, Session};
use crate::error::DecodeError;
use crate::host::HostPicture;

/// How the pattern backend answers (module doc).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Plan {
    /// The open fails with this.
    pub refusal: Option<DecodeError>,
    /// How many opens still find the card gone.
    pub gone: Option<&'static AtomicUsize>,
    /// The frames from the first to before the second fail with the error.
    pub fault: Option<(usize, usize, DecodeError)>,
    /// Counts the pictures drawn: the wanted frames, each of which a real backend copies.
    pub drawn: Option<&'static AtomicUsize>,
}

/// What Direct3D says of a device its driver took away (`DXGI_ERROR_DEVICE_REMOVED`).
pub(crate) const GONE: DecodeError =
    DecodeError::Failed { call: "CreateVideoDecoder", code: -0x7785_FFFB };

/// A test holds the real adapter (`test_support::hardware`, one at a time).
static HARDWARE: AtomicBool = AtomicBool::new(false);

pub(crate) fn hardware_held() -> bool {
    HARDWARE.load(Ordering::Acquire)
}

pub(crate) fn hold_hardware(held: bool) {
    HARDWARE.store(held, Ordering::Release);
}

/// Something drawn: the colour, red, green and blue, at a place of a frame, across and down from 0
/// to 1.
pub type Scene = fn(place: [f32; 2], frame: usize) -> [u8; 3];

static SCENE: RwLock<Option<Scene>> = RwLock::new(None);

/// Draws `scene` instead of the pattern from now on, in the whole process.
pub(crate) fn draw(scene: Scene) {
    *SCENE.write().unwrap_or_else(PoisonError::into_inner) = Some(scene);
}

/// Frame `frame` of `scene` in 8 bits and 4:2:0, as BT.709 has it.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "places in a small picture, and code values of 8 bits"
)]
fn drawn(scene: Scene, (width, height): (usize, usize), frame: usize) -> HostPicture {
    let pts = i64::try_from(frame).unwrap_or(i64::MAX);
    let mut picture =
        HostPicture { width, height, bit_depth: 8, full_chroma: false, pts, data: Vec::new() };
    let mut plane = |(across, down): (usize, usize), base: f32, weights: [f32; 3]| {
        for y in 0..down {
            for x in 0..across {
                let place = [(x as f32 + 0.5) / across as f32, (y as f32 + 0.5) / down as f32];
                let color = scene(place, frame).map(f32::from);
                let own = color.iter().zip(weights).map(|(part, weight)| part * weight);
                picture.data.push((base + own.sum::<f32>()).round() as u8);
            }
        }
    };
    let half = (width.div_ceil(2), height.div_ceil(2));
    plane((width, height), 16.0, [0.1826, 0.6142, 0.0620]);
    plane(half, 128.0, [-0.1006, -0.3386, 0.4392]);
    plane(half, 128.0, [0.4392, -0.3989, -0.0403]);
    picture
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
    fault: Option<(usize, usize, DecodeError)>,
    drawn: Option<&'static AtomicUsize>,
    /// The decoder header went in since the open or the last flush.
    primed: bool,
    /// The last frame since the prime.
    last: Option<usize>,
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
            fault: plan.fault,
            drawn: plan.drawn,
            primed: false,
            last: None,
        })
    }

    fn broken(what: &'static str) -> DecodeError {
        tracing::error!(what, "decode: the pattern backend saw the contract broken");
        DecodeError::Failed { call: what, code: 0 }
    }

    /// Frame `frame`, drawn and counted ([`Plan::drawn`]).
    fn decoded(&self, frame: usize) -> Result<Decoded, DecodeError> {
        if let Some(drawn) = self.drawn {
            drawn.fetch_add(1, Ordering::Relaxed);
        }
        let (width, height) = (self.width, self.height);
        let scene = *SCENE.read().unwrap_or_else(PoisonError::into_inner);
        let picture = if let Some(scene) = scene.filter(|_| self.bit_depth == 8) {
            drawn(scene, (width, height), frame)
        } else {
            let pts = i64::try_from(frame).unwrap_or(i64::MAX);
            picture(width, height, self.bit_depth, self.full_chroma, pts)
        };
        picture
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

    fn send(&mut self, data: &FrameData, is_wanted: bool) -> Result<Option<Decoded>, DecodeError> {
        let frame = data.frame();
        if !self.primed {
            return Err(Self::broken("the decoder header before a sample"));
        }
        match self.last {
            None if !is_keyframe(self.codec, data.bytes()) => {
                return Err(Self::broken("a keyframe after the header"));
            }
            Some(last) if frame != last + 1 => return Err(Self::broken("no gap inside a GOP")),
            _ => {}
        }
        if let Some((_, _, error)) =
            self.fault.filter(|(from, to, _)| (*from..*to).contains(&frame))
        {
            return Err(error);
        }
        self.last = Some(frame);
        is_wanted.then(|| self.decoded(frame)).transpose()
    }

    fn flush(&mut self) {
        self.primed = false;
        self.last = None;
    }
}
