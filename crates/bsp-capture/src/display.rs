//! When a running capture reads its display's colour again (`session` module doc, Colour): only
//! when Windows says the display's colour changed or the game's window is on
//! another monitor now, never on a timer.
//!
//! - **HDR switched and the SDR brightness slider.** Windows raises
//!   `DisplayInformation.AdvancedColorInfoChanged` "if any parameter of the display's Advanced
//!   Color capabilities changes for any reason" \[docs: Use DirectX with Advanced Color, Handling
//!   dynamic display capabilities\]; HDR on or off (Win+Alt+B among the ways) changes its
//!   `CurrentAdvancedColorKind` and the slider its `SdrWhiteLevelInNits` \[docs:
//!   `AdvancedColorInfo`\]. The event comes for the monitor watched (`platform::display`), on a
//!   dispatcher thread of its own, and sets the watch's flag and calls the caller's wake-up.
//!   That it fires for each of the two is \[untested\]: no display setting is
//!   changed by a check.
//! - **The window moved to another monitor.** `GetForMonitor`'s object does not track a window
//!   \[docs: "Window movements are not tracked"\], and a window event hook on the game's window is
//!   banned (rule `anticheat`, AC-03: no `SetWinEventHook`). The game watcher's scan already says
//!   which monitor the game's window is on (`GameSighting::monitor`, every
//!   [`SCAN_INTERVAL`](crate::SCAN_INTERVAL)); the caller hands it to [`ColourWatch::due`], and a
//!   new monitor moves the event to it and counts as a change. So a move is seen within one scan.
//! - **Without the event** (Windows before 11 build 22621, or a start that failed): the monitor
//!   still moves with the scan, and a colour change is read at the session's next resume or
//!   rebuild; [`ColourWatch::due`] says why the event is missing once.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::platform::display::ColourEvents;

/// The flag the event sets and the caller takes (module doc); clones share it.
#[derive(Clone, Debug, Default)]
struct ColourChanges(Arc<AtomicBool>);

impl ColourChanges {
    /// Windows said the watched display's colour changed.
    fn changed(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether a change came since the last take.
    fn take(&self) -> bool {
        self.0.swap(false, Ordering::AcqRel)
    }
}

/// The event's source, started with the first monitor to watch.
enum Source {
    NotStarted,
    Running(ColourEvents),
    /// It did not start; the reason was handed out once.
    Unavailable,
}

/// Follows the colour of the display a capture is on (module doc).
pub struct ColourWatch {
    changes: ColourChanges,
    wake: Arc<dyn Fn() + Send + Sync>,
    source: Source,
    /// The monitor watched (`HMONITOR` as an integer).
    monitor: Option<isize>,
}

/// What [`ColourWatch::due`] says.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ColourDue {
    /// Read the display now: its colour changed, or the capture is on another monitor.
    pub read: bool,
    /// Why no event follows the display, said once.
    pub no_events: Option<String>,
}

impl ColourWatch {
    /// A watch whose events call `wake` (on Windows' dispatcher thread; it must return at once).
    /// Nothing starts before the first monitor.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with_source(Source::NotStarted, wake)
    }

    fn with_source(source: Source, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { changes: ColourChanges::default(), wake: Arc::new(wake), source, monitor: None }
    }

    /// Points the watch at `monitor`, the running capture's (`None`: no capture runs), and says
    /// whether the capture reads its display now (module doc). A move from one monitor to
    /// another is a change; the first monitor is not, as its session read it at its start.
    pub fn due(&mut self, monitor: Option<isize>) -> ColourDue {
        let mut due = ColourDue::default();
        if monitor != self.monitor {
            due.read = self.monitor.is_some() && monitor.is_some();
            self.monitor = monitor;
            due.no_events = self.follow(monitor);
        }
        // A change of a display no capture runs on is no news for the next one.
        due.read |= self.changes.take() && monitor.is_some();
        due
    }

    /// What the event calls: it sets the flag and wakes the caller.
    fn notifier(&self) -> Arc<dyn Fn() + Send + Sync> {
        let changes = self.changes.clone();
        let wake = Arc::clone(&self.wake);
        Arc::new(move || {
            changes.changed();
            wake();
        })
    }

    /// Moves the event to `monitor`; the reason when the events stopped or never started.
    fn follow(&mut self, monitor: Option<isize>) -> Option<String> {
        if matches!(self.source, Source::NotStarted) {
            // Nothing starts before a capture runs.
            monitor?;
            match ColourEvents::start(self.notifier()) {
                Ok(events) => self.source = Source::Running(events),
                Err(error) => {
                    self.source = Source::Unavailable;
                    return Some(format!("display colour events did not start: {error}"));
                }
            }
        }
        let Source::Running(events) = &self.source else { return None };
        let watched = events.watch(monitor);
        watched.err().map(|error| {
            self.source = Source::Unavailable;
            format!("display colour events stopped: {error}")
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use super::*;

    /// Regression: the capture read its display on every 1 Hz health tick; now only an event of
    /// Windows or a new monitor makes it read (module doc). The notification is handed in
    /// through what the event calls, so no display setting changes.
    #[test]
    fn only_a_colour_event_or_a_new_monitor_makes_the_capture_read_its_display() {
        let wakes = Arc::new(AtomicU32::new(0));
        let woken = Arc::clone(&wakes);
        let mut watch = ColourWatch::with_source(Source::Unavailable, move || {
            woken.fetch_add(1, Ordering::Relaxed);
        });
        let read = |watch: &mut ColourWatch, monitor| watch.due(monitor).read;
        assert!(!read(&mut watch, Some(1)), "the first monitor: the start read it");
        for _ in 0..3 {
            assert!(!read(&mut watch, Some(1)), "no event, the same monitor: nothing to read");
        }
        (watch.notifier())();
        assert!(read(&mut watch, Some(1)), "Windows said the colour changed");
        assert!(!read(&mut watch, Some(1)), "one event, one read");
        assert!(read(&mut watch, Some(2)), "the window is on another monitor");
        assert!(!read(&mut watch, Some(2)));
        (watch.notifier())();
        assert!(!read(&mut watch, None), "no capture runs");
        assert!(!read(&mut watch, Some(2)), "a change while none ran is no news");
        assert_eq!(wakes.load(Ordering::Relaxed), 2, "each event woke the caller");
    }
}
