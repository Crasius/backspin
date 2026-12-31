//! A run's capture session, kept while the run is parked (`super`, module doc, Park and
//! Resume).
//!
//! - **Why kept.** Every WGC session that starts and stops grows the process's dedicated GPU
//!   memory, and nothing the app does gives it back (`bsp_capture::session`, Park); stopped and
//!   started at every switch, the sessions of two games grew it at every switch. So a park takes
//!   the sink out of the session ([`Capture::park`]) and keeps the session and the device it runs
//!   on, and the resume builds the conversion and the encoder on that device and hands the session
//!   a new sink ([`take`]). A switch so starts no session and opens no device.
//! - **When a new session starts** ([`kept_device`]): the kept one cannot serve the resume
//!   because its device was lost (a stage saw the loss, or the device reports its removal), its
//!   item closed (the window was destroyed), the target the settings and the sighting now ask
//!   for is another (a retarget, another monitor, another capture source) or its options other
//!   than the cursor changed. The kept session then stops and the resume opens a device and
//!   starts one, as the run's start does. The cursor is switched on the kept session.
//! - **What ends it**: the run's end ([`super::Live::stop`]), a device-loss rebuild (its session
//!   runs on the lost device) and a resume it cannot serve. A failed resume parks it again.
//! - **Target** ([`Wanted`]). The game's window, or its monitor when the settings say so or the
//!   window cannot be captured. A session on the monitor of a game that wants its window is such
//!   a fallback: it is kept, and each resume first tries to start a session on the window (on
//!   the kept device), so a window WGC refused only for a moment, while the game changed it, is
//!   captured again at the next switch. While the window still refuses, that try costs a refused
//!   start and the monitor's session resumes; once it is captured, the monitor's session stops.
//!
//! [`Session`] is what this needs of a capture session, so its tests count the starts of a fake
//! (`fake`).

use std::sync::Arc;

use bsp_capture::{CaptureOptions, CaptureSession, CaptureTarget, CapturedFrame};
use bsp_gpu::GpuDevice;
use bsp_model::settings::CaptureSource;

use crate::frame::capture::CAPTURE_BUFFERS;

/// What a run's capture needs of a WGC session (`bsp_capture::CaptureSession`).
pub(crate) trait Session {
    /// Drops the sink; the session stays.
    fn park(&mut self);
    /// Hands frames to `sink` again.
    fn resume<F>(&mut self, sink: F) -> Result<(), String>
    where
        F: FnMut(CapturedFrame) + Send + 'static;
    fn target(&self) -> CaptureTarget;
    fn options(&self) -> CaptureOptions;
    /// The captured item closed: the window was destroyed or the monitor went away.
    fn closed(&self) -> bool;
    fn set_cursor(&mut self, on: bool) -> Result<(), String>;
    fn stop(self);
}

impl Session for CaptureSession {
    fn park(&mut self) {
        CaptureSession::park(self);
        #[cfg(test)]
        super::probe::rests(self.target(), &self.stats());
    }

    fn resume<F>(&mut self, sink: F) -> Result<(), String>
    where
        F: FnMut(CapturedFrame) + Send + 'static,
    {
        CaptureSession::resume(self, sink).map_err(|e| e.to_string())
    }

    fn target(&self) -> CaptureTarget {
        CaptureSession::target(self)
    }

    fn options(&self) -> CaptureOptions {
        CaptureSession::options(self)
    }

    fn closed(&self) -> bool {
        self.stats().closed
    }

    fn set_cursor(&mut self, on: bool) -> Result<(), String> {
        CaptureSession::set_cursor(self, on).map_err(|e| e.to_string())
    }

    fn stop(self) {
        #[cfg(test)]
        super::probe::rests(self.target(), &self.stats());
        match CaptureSession::stop(self) {
            Ok(stats) if stats.pools > 0 => {
                tracing::error!("the capture ended with frames out, which keep their pool open");
            }
            Ok(stats) => tracing::info!(
                "frames with one, two and more of the capture's {CAPTURE_BUFFERS} buffers out: {:?}",
                stats.lent
            ),
            Err(error) => tracing::warn!("the capture did not stop cleanly: {error}"),
        }
    }
}

/// What the stages that begin want to capture (module doc, Target).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wanted {
    pub(crate) source: CaptureSource,
    /// The game's window (`HWND` as an integer).
    pub(crate) window: isize,
    /// The game's monitor (`HMONITOR` as an integer).
    pub(crate) monitor: isize,
    pub(crate) options: CaptureOptions,
}

impl Wanted {
    /// Whether a session on `target` captures what this wants.
    fn served_by(&self, target: CaptureTarget) -> bool {
        target == CaptureTarget::Monitor(self.monitor)
            || (self.source == CaptureSource::GameWindow
                && target == CaptureTarget::Window(self.window))
    }
}

/// The run's capture session and the device it runs on, running or parked (module doc).
pub(crate) struct Capture<S = CaptureSession, D = Arc<GpuDevice>> {
    session: S,
    device: D,
    parked: bool,
}

impl<S: Session, D> Capture<S, D> {
    /// The session while it hands frames to the stages; `None` while parked.
    pub(crate) fn running(&self) -> Option<&S> {
        (!self.parked).then_some(&self.session)
    }

    /// [`Capture::running`], to change.
    pub(crate) fn running_mut(&mut self) -> Option<&mut S> {
        (!self.parked).then_some(&mut self.session)
    }

    /// The device the session runs on.
    pub(crate) fn device(&self) -> &D {
        &self.device
    }

    /// Shows or hides the cursor, running or parked (`super::changes`, Cursor).
    pub(crate) fn set_cursor(&mut self, on: bool) -> Result<(), String> {
        self.session.set_cursor(on)
    }

    /// Drops the sink and keeps the session (module doc, Why kept); a parked one stays.
    pub(crate) fn park(&mut self) {
        if !self.parked {
            self.session.park();
            self.parked = true;
        }
    }

    pub(crate) fn stop(self) {
        self.session.stop();
    }

    /// Whether the session is the monitor fallback of a window `wanted` asks for (module doc,
    /// Target).
    fn falls_back(&self, wanted: &Wanted) -> bool {
        wanted.source == CaptureSource::GameWindow
            && self.session.target() == CaptureTarget::Monitor(wanted.monitor)
    }

    /// Why the kept session cannot serve `wanted`; `None` when it can (module doc, When a new
    /// session starts).
    fn refuses(&self, wanted: &Wanted, device_lost: bool) -> Option<&'static str> {
        let without_cursor = |options: CaptureOptions| CaptureOptions { cursor: false, ..options };
        if device_lost {
            Some("its device was lost")
        } else if self.session.closed() {
            Some("the captured window closed")
        } else if !wanted.served_by(self.session.target()) {
            Some("the capture target changed")
        } else if without_cursor(self.session.options()) != without_cursor(wanted.options) {
            Some("the capture options changed")
        } else {
            None
        }
    }
}

/// The device the stages of a resume run on: the kept session's when it can serve `wanted`;
/// else the kept session stops and `None` asks for a new device (module doc, When a new session
/// starts). `device_lost`: whether the kept session's device was lost.
pub(crate) fn kept_device<S: Session, D: Clone>(
    slot: &mut Option<Capture<S, D>>,
    wanted: &Wanted,
    device_lost: bool,
) -> Option<D> {
    let kept = slot.as_ref()?;
    let Some(why) = kept.refuses(wanted, device_lost) else {
        return Some(kept.device.clone());
    };
    tracing::info!("a new capture session: {why}");
    if let Some(kept) = slot.take() {
        kept.stop();
    }
    None
}

/// Captures for the stages that begin on `device`: a parked session takes a new sink (module
/// doc, Why kept), after a try of the window when it is a window's monitor fallback (module
/// doc, Target); else a session starts on the window or the monitor `wanted` names, the monitor
/// when the window cannot be captured. `sink` makes a sink for each try; `start` starts a
/// session on a target with one.
pub(crate) fn take<S, D, F>(
    slot: &mut Option<Capture<S, D>>,
    device: D,
    wanted: &Wanted,
    mut sink: impl FnMut() -> F,
    mut start: impl FnMut(CaptureTarget, F) -> Result<S, String>,
) -> Result<(), String>
where
    S: Session,
    F: FnMut(CapturedFrame) + Send + 'static,
{
    if slot.as_ref().is_some_and(|kept| kept.parked && kept.falls_back(wanted)) {
        match start(CaptureTarget::Window(wanted.window), sink()) {
            Ok(session) => {
                tracing::info!("the game window can be captured again; its monitor's capture ends");
                if let Some(old) = slot.take() {
                    old.stop();
                }
                *slot = Some(Capture { session, device, parked: false });
                return Ok(());
            }
            Err(error) => tracing::info!("the game window still cannot be captured: {error}"),
        }
    }
    if let Some(kept) = slot.as_mut().filter(|kept| kept.parked) {
        if kept.session.options().cursor != wanted.options.cursor
            && let Err(error) = kept.session.set_cursor(wanted.options.cursor)
        {
            tracing::warn!("the kept capture's cursor switch: {error}");
        }
        match kept.session.resume(sink()) {
            Ok(()) => {
                kept.parked = false;
                return Ok(());
            }
            Err(error) => tracing::warn!("the kept capture did not resume: {error}"),
        }
    }
    if let Some(old) = slot.take() {
        old.stop();
    }
    let monitor = CaptureTarget::Monitor(wanted.monitor);
    let session = match wanted.source {
        CaptureSource::Monitor => start(monitor, sink()),
        CaptureSource::GameWindow => {
            start(CaptureTarget::Window(wanted.window), sink()).or_else(|error| {
                tracing::warn!(
                    "the game window cannot be captured, capturing its monitor: {error}"
                );
                start(monitor, sink())
            })
        }
    }?;
    *slot = Some(Capture { session, device, parked: false });
    Ok(())
}

/// A capture session starts; test builds count it (`super::probe::capture_starts`).
pub(crate) fn started() {
    #[cfg(test)]
    super::probe::capture_started();
}

#[cfg(test)]
#[path = "capture_fake.rs"]
pub(crate) mod fake;

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
