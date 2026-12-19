//! The microphone meter of the Audio page (`PipelineCommand::MeterMicrophone`).
//!
//! - **A capture of its own.** The meter opens the chosen microphone as a shared-mode WASAPI
//!   stream on a capture thread of its own (`bsp_audio::AudioCapture` with a
//!   `bsp_audio::LevelMeter`), whether a session runs or not, so it works before the first game
//!   and never touches a session's tracks. Shared mode lets a running session record the same
//!   microphone beside it.
//! - **A lease.** Each request holds the meter for `MIC_METER_LEASE` (3 s) from its arrival; the
//!   app repeats it while the page is open. The control thread's tick stops the meter once the
//!   lease ran out, so a closed or crashed app leaves no open microphone. A request for another
//!   device restarts it on that one. While no game runs, the tick comes every watcher scan
//!   (1.5 s), so the meter stops at the latest that long after its lease.
//! - **Levels.** The capture thread sends each level into the control channel with `try_send`
//!   (`ControlMessage::MicLevel`); a full channel drops that level, the next one follows within
//!   50 ms. The control thread hands on only the levels of a running meter, as
//!   `PipelineEvent::MicLevel`, at most 20 a second.
//! - **Failure.** A microphone that does not open is a failure of "Test your microphone" with
//!   its reason; the next request tries again.
//!
//! [`MicMeter`] holds the lease logic over any running handle, so it is tested without a device.

use std::sync::mpsc::SyncSender;

use bsp_audio::{AudioCapture, CaptureSource, LevelMeter};
use bsp_model::clip::AudioTrackKind;
use bsp_model::control::{MIC_METER_LEASE, MicLevel};
use bsp_model::time::{Clock, Timestamp};

use super::{Control, ControlMessage};

/// A request of the app for `device` (module doc).
pub(super) fn request(control: &mut Control, device: Option<String>) -> Result<(), String> {
    let now = control.clock.now();
    let (sender, clock) = (control.sender.clone(), control.clock.clone());
    control.mic_meter.request(device, now, |device| {
        tracing::info!("the microphone meter starts");
        let meter = LevelMeter::new(level_sink(sender));
        let source = CaptureSource::Microphone { device };
        AudioCapture::start(AudioTrackKind::Microphone, source, clock, meter)
            .map_err(|error| error.to_string())
    })
}

/// Stops the meter once its lease ran out (module doc, A lease).
pub(super) fn tick(control: &mut Control, now: Timestamp) {
    if control.mic_meter.tick(now) {
        tracing::info!("the microphone meter stopped: the app no longer asks for it");
    }
}

/// The capture thread's outlet: each level into the control channel (module doc, Levels).
fn level_sink(sender: SyncSender<ControlMessage>) -> impl FnMut(f32) + Send {
    move |peak| {
        // A full channel drops this level; the next one follows within 50 ms (module doc).
        let _dropped = sender.try_send(ControlMessage::MicLevel(MicLevel::from_peak(peak)));
    }
}

/// The meter's state (module doc). `H` is the running capture; dropping it stops it.
pub(super) struct MicMeter<H> {
    running: Option<Running<H>>,
}

struct Running<H> {
    device: Option<String>,
    until: Timestamp,
    _capture: H,
}

impl<H> Default for MicMeter<H> {
    fn default() -> Self {
        Self { running: None }
    }
}

impl<H> MicMeter<H> {
    /// A request at `now` for `device`: extends the lease of a meter on the same device, else
    /// starts one with `start` (module doc, A lease).
    pub(super) fn request<E>(
        &mut self,
        device: Option<String>,
        now: Timestamp,
        start: impl FnOnce(Option<String>) -> Result<H, E>,
    ) -> Result<(), E> {
        let until = now + MIC_METER_LEASE;
        if let Some(running) = self.running.as_mut().filter(|running| running.device == device) {
            running.until = until;
            return Ok(());
        }
        // The old capture closes before the new one opens.
        self.running = None;
        let capture = start(device.clone())?;
        self.running = Some(Running { device, until, _capture: capture });
        Ok(())
    }

    /// Stops the meter once its lease ran out at `now`; `true` when it stopped.
    pub(super) fn tick(&mut self, now: Timestamp) -> bool {
        let over = self.running.as_ref().is_some_and(|running| now >= running.until);
        if over {
            self.running = None;
        }
        over
    }

    pub(super) fn is_running(&self) -> bool {
        self.running.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use bsp_model::time::TimeSpan;

    use super::*;

    /// A capture that notes its opening and its closing.
    struct Fake<'a> {
        device: Option<String>,
        log: &'a RefCell<Vec<String>>,
    }

    impl Drop for Fake<'_> {
        fn drop(&mut self) {
            self.log.borrow_mut().push(format!("close {:?}", self.device));
        }
    }

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_hns(0) + TimeSpan::from_secs(secs)
    }

    #[test]
    fn the_meter_runs_while_the_app_renews_its_lease_and_stops_once_it_runs_out() {
        let log = RefCell::new(Vec::new());
        let start = |device: Option<String>| -> Result<Fake<'_>, String> {
            log.borrow_mut().push(format!("open {device:?}"));
            Ok(Fake { device, log: &log })
        };
        let mut meter = MicMeter::default();
        meter.request(None, at(0), start).unwrap();
        meter.request(None, at(1), start).unwrap();
        assert!(!meter.tick(at(3)), "renewed at 1 s: runs until 4 s");
        assert!(meter.is_running());
        meter.request(Some("usb".to_owned()), at(3), start).unwrap();
        assert!(!meter.tick(at(5)));
        assert!(meter.tick(at(6)), "the lease of 3 s ran out");
        assert!(!meter.is_running() && !meter.tick(at(9)));
        assert_eq!(
            *log.borrow(),
            ["open None", "close None", "open Some(\"usb\")", "close Some(\"usb\")"],
            "one capture per device, the old one closed before the new one opens"
        );
    }

    #[test]
    fn a_microphone_that_does_not_open_leaves_the_meter_stopped_and_the_next_request_retries() {
        let mut meter: MicMeter<()> = MicMeter::default();
        let failed = meter.request(None, at(0), |_| Err("no microphone"));
        assert_eq!(failed, Err("no microphone"));
        assert!(!meter.is_running());
        meter.request(None, at(1), |_| Ok::<(), &str>(())).unwrap();
        assert!(meter.is_running());
    }
}
