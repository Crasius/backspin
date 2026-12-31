//! The pattern backend and the real adapter for tests (feature `test-support`).
//!
//! - **By default** a test build decodes on the pattern backend ([`crate::process`]): nothing
//!   is decoded, every frame is drawn from its sample's pts ([`picture`]), and the backend checks
//!   the decode contract. So the walkthroughs of every crate above stay hermetic, with no GPU.
//! - **A refusal** is a GPU of its own ([`refusing`]) that a test hands to the player or a still;
//!   nothing process-wide changes, so tests in parallel do not see it.
//! - **The real adapter** ([`hardware`]) is for the ignored `gpu` tests: while its guard lives,
//!   [`crate::process`] answers the settings' adapter. It is process-wide; run those tests alone
//!   (`--ignored --test-threads=1`).

use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bsp_gpu::GpuDevice;

use crate::error::DecodeError;
use crate::gpu::Gpu;
use crate::pattern::{Plan, hardware_held, hold_hardware};

pub use crate::pattern::{Scene, picture};

/// The pattern backend draws `scene` from now on, in the whole process: for a test that makes
/// pictures people look at, alone in its process.
pub fn draw(scene: Scene) {
    crate::pattern::draw(scene);
}

/// The pattern backend's GPU: it decodes every stream and hands each frame out at once.
pub fn pattern() -> Gpu {
    Gpu::pattern(Plan::default())
}

/// The pattern backend failing with `error` at the frames from `from` to before `to`.
pub fn failing((from, to): (usize, usize), error: DecodeError) -> Gpu {
    Gpu::pattern(Plan { fault: Some((from, to, error)), ..Plan::default() })
}

/// The pattern backend counting in `drawn` every frame that left the decoder: what a card copies.
pub fn counting(drawn: &'static AtomicUsize) -> Gpu {
    Gpu::pattern(Plan { drawn: Some(drawn), ..Plan::default() })
}

/// A GPU whose every open fails with `error`.
pub fn refusing(error: DecodeError) -> Gpu {
    Gpu::pattern(Plan { refusal: Some(error), ..Plan::default() })
}

/// A GPU whose card is gone for the next `opens` opens, each of which counts it down, as while its driver
/// is updated.
pub fn gone_for(opens: &'static AtomicUsize) -> Gpu {
    Gpu::pattern(Plan { gone: Some(opens), ..Plan::default() })
}

/// The device of a GPU that is the pattern backend: Windows' software renderer, one for the process. It decodes
/// nothing, but whoever draws a picture of their own beside the video needs one.
pub(crate) fn software() -> Result<Arc<GpuDevice>, DecodeError> {
    static ONE: Mutex<Weak<GpuDevice>> = Mutex::new(Weak::new());
    let mut one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(device) = one.upgrade() {
        return Ok(device);
    }
    let device = bsp_gpu::software_device().map_err(|_| DecodeError::NoAdapter)?;
    *one = Arc::downgrade(&device);
    Ok(device)
}

/// bsp-media's synthetic fixture streams whose frame hashes `FFmpeg` listed
/// (`tests/fixtures/README.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixture {
    /// `testsrc.obu`: 90 frames.
    Av1,
    /// `hevc_320x180_36.bin`.
    Hevc,
    /// `h264_320x180_36.bin`.
    H264,
    /// `hevc444_320x180_36.bin`.
    Hevc444,
}

/// The MD5 of each frame of `fixture` in display order, in lower-case hex, as `ffmpeg -f
/// framemd5` lists it: the hash of the frame's [`HostPicture::data`](crate::HostPicture).
pub fn frame_md5s(fixture: Fixture) -> Vec<&'static str> {
    let list = match fixture {
        Fixture::Av1 => include_str!("../tests/fixtures/framemd5/av1.framemd5"),
        Fixture::Hevc => include_str!("../tests/fixtures/framemd5/hevc.framemd5"),
        Fixture::H264 => include_str!("../tests/fixtures/framemd5/h264.framemd5"),
        Fixture::Hevc444 => include_str!("../tests/fixtures/framemd5/hevc444.framemd5"),
    };
    md5s_of(list)
}

/// The hashes in a list `ffmpeg -f framemd5` wrote.
pub fn md5s_of(list: &str) -> Vec<&str> {
    let frames = list.lines().filter(|line| !line.starts_with('#'));
    frames.filter_map(|line| line.rsplit(',').next()).map(str::trim).collect()
}

/// The real adapter in place of the pattern backend, for as long as the value lives (module
/// doc).
pub struct Hardware {
    _alone: MutexGuard<'static, ()>,
}

impl Drop for Hardware {
    fn drop(&mut self) {
        hold_hardware(false);
    }
}

/// Whether a test holds the real adapter.
pub fn is_hardware_held() -> bool {
    hardware_held()
}

/// Decode on the real adapter until the returned value drops (module doc).
pub fn hardware() -> Hardware {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    hold_hardware(true);
    Hardware { _alone: alone }
}
