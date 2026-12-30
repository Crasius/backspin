//! The frame pool of a session as one thing ([`Pool`]): its buffers, the frames of it that are out
//! and its end.
//!
//! - **A frame keeps its pool.** One that was handed on ([`CaptureBuffer`]) goes back when it drops,
//!   on whatever thread, and until then its pool stays open. So no pool closes under a frame the
//!   card still reads, and nobody waits for one.
//! - **The end.** A session that stops or starts anew lets go of its pool. The last one that holds
//!   it closes it with its WGC session: whoever lets go when no frame is out, else the frame that
//!   comes back last. [`CaptureStats::pools`](crate::CaptureStats::pools) counts the ones that are
//!   open, two while a former one still has frames out.
//! - **Another size** is made with no frame out ([`Pool::is_whole`]), and only where frames come in
//!   (`platform::wgc`, the callback). Nobody else hands one on, so none goes out meanwhile, and the
//!   thread that gives the last one back has no work with it.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureSession,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use crate::session::CaptureCounters;

/// Module doc.
#[derive(Debug)]
pub(crate) struct Pool {
    pub(crate) frames: Direct3D11CaptureFramePool,
    pub(crate) session: GraphicsCaptureSession,
    /// The frames that are out.
    out: AtomicUsize,
    counters: Arc<CaptureCounters>,
}

impl Pool {
    pub(crate) fn new(
        frames: Direct3D11CaptureFramePool,
        session: GraphicsCaptureSession,
        counters: Arc<CaptureCounters>,
    ) -> Arc<Self> {
        counters.pool_opened();
        Arc::new(Self { frames, session, out: AtomicUsize::new(0), counters })
    }

    /// No frame is out; none goes out while the caller is the frame callback.
    pub(crate) fn is_whole(&self) -> bool {
        // Behind the `Close` of the last one that came back.
        self.out.load(Ordering::Acquire) == 0
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        if self.session.Close().and(self.frames.Close()).is_err() {
            self.counters.failure();
        }
        self.counters.pool_closed();
    }
}

/// A frame of the pool; its buffer goes back when this drops.
#[derive(Debug)]
pub(crate) struct LentFrame {
    pub(crate) frame: Direct3D11CaptureFrame,
    /// Goes after the frame, and closes with the last one.
    pool: Arc<Pool>,
}

impl LentFrame {
    pub(crate) fn new(frame: Direct3D11CaptureFrame, pool: Arc<Pool>) -> Self {
        let others = pool.out.fetch_add(1, Ordering::Relaxed);
        pool.counters.lent(others);
        Self { frame, pool }
    }
}

impl Drop for LentFrame {
    fn drop(&mut self) {
        if self.frame.Close().is_err() {
            self.pool.counters.failure();
        }
        self.pool.out.fetch_sub(1, Ordering::Release);
    }
}

/// A buffer of the frame pool with the picture in it; it goes back to the pool when this drops
/// (`session` module doc, Sink).
#[derive(Debug)]
pub struct CaptureBuffer {
    texture: ID3D11Texture2D,
    /// `None` for a texture that is no pool's ([`CaptureBuffer::of`]).
    _lent: Option<LentFrame>,
    /// Goes with the buffer ([`CaptureBuffer::telling`]).
    #[cfg(feature = "test-support")]
    _tells: Option<std::sync::mpsc::Sender<()>>,
}

impl CaptureBuffer {
    pub(crate) fn lent(texture: ID3D11Texture2D, frame: LentFrame) -> Self {
        Self { _lent: Some(frame), ..Self::of(texture) }
    }

    /// A texture that is no pool's, for the tests of what comes after the capture.
    pub fn of(texture: ID3D11Texture2D) -> Self {
        Self {
            texture,
            _lent: None,
            #[cfg(feature = "test-support")]
            _tells: None,
        }
    }

    /// [`Self::of`] that lets go of `back` when it would go back to its pool: a test's receiver
    /// ends with the last of them.
    #[cfg(feature = "test-support")]
    pub fn telling(texture: ID3D11Texture2D, back: std::sync::mpsc::Sender<()>) -> Self {
        Self { _tells: Some(back), ..Self::of(texture) }
    }

    pub fn texture(&self) -> &ID3D11Texture2D {
        &self.texture
    }
}
