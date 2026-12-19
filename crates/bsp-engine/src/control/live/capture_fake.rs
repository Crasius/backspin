//! A fake capture session that counts what it is asked ([`super::Session`]), for the tests of
//! [`super`] and the capture slot of a buffer without threads (`super::super::Live`,
//! `fake_capture`): it parks, resumes and stops as the run's capture does, without a GPU.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bsp_capture::{CaptureOptions, CaptureTarget, CapturedFrame};
use bsp_model::settings::CaptureSource;
use bsp_model::units::FrameRate;

use super::{Capture, Session, Wanted};

/// The fake game's window and monitor.
pub(crate) const WINDOW: isize = 0x10;
pub(crate) const MONITOR: isize = 0x20;

/// What the fake sessions of one test did, and what they refuse next.
#[derive(Default)]
pub(crate) struct Log {
    starts: AtomicU32,
    window_tries: AtomicU32,
    resumes: AtomicU32,
    stops: AtomicU32,
    /// Window starts fail while set.
    pub(crate) refuse_window: AtomicBool,
    /// The next resume fails.
    pub(crate) refuse_resume: AtomicBool,
}

impl Log {
    /// Sessions started, resumes and stops so far.
    pub(crate) fn counts(&self) -> (u32, u32, u32) {
        let get = |count: &AtomicU32| count.load(Ordering::Relaxed);
        (get(&self.starts), get(&self.resumes), get(&self.stops))
    }

    /// Starts tried on a window, refused or not.
    pub(crate) fn window_tries(&self) -> u32 {
        self.window_tries.load(Ordering::Relaxed)
    }
}

fn add(count: &AtomicU32) {
    count.fetch_add(1, Ordering::Relaxed);
}

pub(crate) struct Fake {
    log: Arc<Log>,
    pub(crate) target: CaptureTarget,
    pub(crate) options: CaptureOptions,
    pub(crate) closed: bool,
    /// Whether it hands frames on.
    pub(crate) sink: bool,
}

impl Session for Fake {
    fn park(&mut self) {
        self.sink = false;
    }

    fn resume<F>(&mut self, _sink: F) -> Result<(), String>
    where
        F: FnMut(&CapturedFrame<'_>) + Send + 'static,
    {
        if self.log.refuse_resume.swap(false, Ordering::Relaxed) {
            return Err("refused".to_owned());
        }
        add(&self.log.resumes);
        self.sink = true;
        Ok(())
    }

    fn target(&self) -> CaptureTarget {
        self.target
    }

    fn options(&self) -> CaptureOptions {
        self.options
    }

    fn closed(&self) -> bool {
        self.closed
    }

    fn set_cursor(&mut self, on: bool) -> Result<(), String> {
        self.options.cursor = on;
        Ok(())
    }

    fn stop(self) {
        add(&self.log.stops);
    }
}

/// The fake game's capture from `source`, at 60 fps.
pub(crate) fn wanted(source: CaptureSource) -> Wanted {
    Wanted {
        source,
        window: WINDOW,
        monitor: MONITOR,
        options: CaptureOptions::for_rate(FrameRate::fps(60)),
    }
}

/// A sink that does nothing; the fake never calls it.
pub(crate) fn sink() -> impl FnMut(&CapturedFrame<'_>) + Send + 'static {
    |_frame: &CapturedFrame<'_>| {}
}

/// Starts a fake session on a target with `options`, as `CaptureSession::start` does; a window
/// fails while the log refuses windows.
pub(crate) fn starter<F>(
    log: &Arc<Log>,
    options: CaptureOptions,
) -> impl FnMut(CaptureTarget, F) -> Result<Fake, String> {
    move |target, _sink| {
        if matches!(target, CaptureTarget::Window(_)) {
            add(&log.window_tries);
            if log.refuse_window.load(Ordering::Relaxed) {
                return Err("the window refused".to_owned());
            }
        }
        add(&log.starts);
        Ok(Fake { log: Arc::clone(log), target, options, closed: false, sink: true })
    }
}

/// The capture slot of a buffer without threads: a fake session on the fake game's window, on
/// no device, taken, parked and stopped by the buffer as its real capture is.
pub(crate) struct Slot {
    log: Arc<Log>,
    capture: Option<Capture<Fake, ()>>,
}

impl Slot {
    /// A slot whose capture runs, and its log.
    pub(crate) fn running() -> (Self, Arc<Log>) {
        let log = Arc::new(Log::default());
        let mut slot = Self { log: Arc::clone(&log), capture: None };
        slot.take().expect("the fake capture starts");
        (slot, log)
    }

    /// Captures for the stages that begin, as `Live::start_video` does: the kept session when
    /// it can serve them, else a new one.
    pub(crate) fn take(&mut self) -> Result<(), String> {
        let wanted = wanted(CaptureSource::GameWindow);
        // No device to keep or open: only whether the kept session stops counts here.
        if super::kept_device(&mut self.capture, &wanted, false).is_none() {
            tracing::debug!("the fake capture starts a session");
        }
        super::take(&mut self.capture, (), &wanted, sink, starter(&self.log, wanted.options))
    }

    pub(crate) fn park(&mut self) {
        if let Some(capture) = self.capture.as_mut() {
            capture.park();
        }
    }

    pub(crate) fn stop(&mut self) {
        if let Some(capture) = self.capture.take() {
            capture.stop();
        }
    }

    /// Whether a session is kept and whether it hands frames on.
    pub(crate) fn state(&self) -> Option<bool> {
        self.capture.as_ref().map(|capture| capture.running().is_some_and(|s| s.sink))
    }
}
