//! The evidence's and the watcher's reads of another process, one safe call each, for the
//! anti-cheat proof `tools/ac-proof` (rule `anticheat`, AC-02, AC-03): the tool counts
//! the system calls and the handles each of them makes in its own process. They are the
//! product's own code paths (`platform`), not copies: what the tool proves is what the recorder
//! runs. Nothing in the recorder calls this module.

use std::time::Duration;

use crate::evidence::rule::BUCKETS;
use crate::evidence::{CadenceProbe, Desk, GpuCounters, Probed};
use crate::platform::desktop::{self, Desktop};
use crate::platform::gpu::PerfCounters;
use crate::platform::probe::WgcProbe;
use crate::platform::process::{self, ImageQuery};
use crate::platform::signals::PlatformDesk;

/// One read of a process's `GPU Engine` counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterRead {
    /// The running times of its 3D and decode engines, in 100 ns.
    Times { three_d: u64, decode: u64 },
    /// The process has no engine instance.
    NoInstance,
    /// The counter set cannot be read.
    Unavailable,
}

/// The counters as the evidence reads them (`platform::gpu`): one query per pid.
#[derive(Default)]
pub struct Counters(PerfCounters);

impl Counters {
    /// One read of `pid`'s engines; the first opens its query.
    pub fn read(&mut self, pid: u32) -> CounterRead {
        match self.0.read(pid) {
            Ok(Some(times)) => CounterRead::Times { three_d: times.three_d, decode: times.decode },
            Ok(None) => CounterRead::NoInstance,
            Err(_) => CounterRead::Unavailable,
        }
    }

    /// Closes `pid`'s query.
    pub fn close(&mut self, pid: u32) {
        self.0.close(pid);
    }
}

/// The image path of `pid` as the watcher's name cache reads it (`platform::process`): the
/// kernel's process table first, the limited open only where that fails. `None` when both fail.
pub fn image_path(pid: u32) -> Option<String> {
    match process::image_path(pid) {
        ImageQuery::Path(path) => Some(path),
        ImageQuery::Denied | ImageQuery::Failed => None,
    }
}

/// The evidence's polls besides the counters and the probe (`platform::signals`).
pub struct Polls(PlatformDesk);

impl Default for Polls {
    fn default() -> Self {
        Self(PlatformDesk::new())
    }
}

impl Polls {
    /// Whether input arrived since the last poll (`GetLastInputInfo`, `XInputGetState`).
    pub fn input(&mut self) -> bool {
        self.0.input()
    }

    /// Whether Windows' own game list names the image `path` (the registry hint).
    pub fn known_to_windows(&mut self, path: &str) -> bool {
        self.0.known_to_windows(path)
    }

    /// Whether `hwnd` runs in exclusive full screen (`SHQueryUserNotificationState`).
    pub fn exclusive(&mut self, hwnd: isize) -> bool {
        self.0.exclusive(hwnd)
    }

    /// The stage-0 facts of `hwnd`: maximised, menu bar, the shell's window.
    pub fn front(&mut self, hwnd: isize) -> (bool, bool, bool) {
        let front = self.0.front(hwnd);
        (front.maximized, front.menu, front.shell)
    }

    /// The title of `hwnd`.
    pub fn title(&mut self, hwnd: isize) -> String {
        self.0.title(hwnd)
    }
}

/// One window of a desktop scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScannedWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub area: u64,
    pub minimized: bool,
}

/// The watcher's desktop scan with its name cache (`platform::desktop`).
pub struct Scanner(Desktop);

impl Default for Scanner {
    fn default() -> Self {
        Self(Desktop::new())
    }
}

impl Scanner {
    /// One scan: the eligible top-level windows, and the image path of each new process.
    pub fn scan(&mut self) -> Vec<ScannedWindow> {
        let seen = self.0.scan();
        let window = |w: &crate::watcher::WindowInfo| ScannedWindow {
            hwnd: w.hwnd,
            pid: w.pid,
            area: w.area,
            minimized: w.minimized,
        };
        seen.windows.iter().map(window).collect()
    }
}

/// The process that owns the foreground window (the focus poll).
pub fn foreground_process() -> Option<u32> {
    desktop::foreground_process()
}

/// One cadence probe of `hwnd` (`platform::probe`), waited for: the arrivals per 500 ms bucket,
/// `None` when it could not run.
#[expect(clippy::disallowed_methods, reason = "the proof tool's own thread waits for its probe")]
pub fn probe(hwnd: isize) -> Option<[u32; BUCKETS]> {
    let mut probe = WgcProbe::default();
    if !probe.start(hwnd) {
        return None;
    }
    loop {
        match probe.collect() {
            Probed::Running => std::thread::sleep(Duration::from_millis(50)),
            Probed::Counted(buckets) => return Some(buckets),
            Probed::Failed => return None,
        }
    }
}
