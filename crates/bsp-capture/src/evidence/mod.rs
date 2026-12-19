//! Dynamic game detection (the design is `docs/games.md`, Games without a profile): whether a
//! program is a game, decided by what its running process does, never by its name. It is the only
//! way a program without a catalog entry and without the user's word becomes a game: the watcher
//! (`crate::watcher`) records a new store game, a program Windows' own game list names and an
//! unknown program only once its process passed the rule, and a remembered found game only once its
//! start check passed.
//!
//! - **The rule** (pure, [`rule`]). A program is a game when its own process draws with the GPU
//!   (G1: the `GPU Engine` 3D running time of its pid advances in 3 of 4 scans after the first
//!   read), it is not decoding video (G2: the decode running time advances in at most 1 of those
//!   scans), it presents frames continuously (G3: a 3 s WGC probe of its window counts at least
//!   10 arrivals in each 500 ms; exclusive full screen passes), and somebody plays it (G4: input
//!   in 4 of 8 consecutive scans, counted from the first read; once G1 to G3 passed the attempt
//!   waits for it up to 200 scans, so a loading screen nobody touches is found at the first
//!   play). G0 before any read: no candidate is the shell's window, a program of our own install
//!   folder or a process with an overlay window (topmost, layered, click-through); an unknown
//!   program's window is not maximised and has no menu bar. No utilisation threshold and no
//!   program name, so it reads the same on any GPU.
//! - **Who is judged, in which window** ([`process::Row`]). A listed game, a game the user added
//!   and one switched off: never. A remembered found game (store or evidence) whose executable
//!   the entry holds: the start check while a window of it is shown (not minimised), or the whole
//!   rule once while the entry is unjudged (`DetectedGame::judged`). A new program in a store's
//!   folder or one Windows' own game list names (`GameConfigStore`, read once per process): the
//!   rule while a window of it is in front, in any shape. Any other program: the rule while its
//!   window in front held full screen for two scans and no other game runs.
//! - **Start check.** A remembered found game records only after its 3D running time advanced in
//!   2 scans (at most 4 after the first read). One that fails while it is not in front waits for
//!   the front (a game that pauses rendering in the background passes there, without a strike);
//!   one that fails in front goes through the retry ladder and is a miss.
//! - **Not yet** ([`rule::Wait`]). A minimised, hidden or background window, a process before its
//!   first frame, an intro video and a loading screen cost nothing and settle nothing. The retry
//!   ladder (no device, idle, video, still) tries again 10 and 40 scans later (15 s, 60 s), then
//!   the gate fails for good.
//! - **Arming** ([`process`]). Every attempt starts on what the scan already sees, compared with
//!   what the process showed at its last wait or verdict: its first sight (also the recorder
//!   starting while the game runs), a new top-level window, a window that came to the front, was
//!   restored or entered or left full screen, a new catalog, the other game gone, the ladder's
//!   scan. No timer, no hook, no periodic re-check: a process that waits or is settled makes no
//!   call. At most 6 attempts per process (one more per new window, at most 12; our own numbers).
//!   A process is known by its pid while it has a window, as the watcher's name cache knows it:
//!   its start time would be a second read through its handle (AC-02).
//! - **Misses** (`DetectedGame::misses`). A process of a remembered found game that ended without
//!   passing, although a check ran to its end in front, is reported once
//!   ([`Evidence::take_missed`]); the recorder counts it and removes the entry at the third.
//! - **Counters unavailable** ([`Unavailable`]: the counter set cannot be read at all). A
//!   remembered found game passes (fail open: a missing counter set must not cost a game its
//!   recording). A new store or hinted program is judged by G0, G3 and G4 alone. An unknown
//!   program gets no verdict (`unavailable`, logged once per process); it waits for the next
//!   arming event, and "Add a game" records it meanwhile.
//! - **Decision log** ([`log`]): one JSON line per ended attempt, in the folder the watcher is
//!   built with (`bsp_store::AppPaths::discovery_logs_dir`), one file per UTC date: the
//!   executable's file name (no path, no window title; rule `desktop`), what it was judged as,
//!   the arming event, the stage-0 facts, per scan the 3D and decode deltas, the input of the
//!   last eight scans, the probe's buckets, and the state with its gate or wait. A watcher built
//!   without a folder writes none.
//! - **What it reads** (rule `anticheat`, AC-02, AC-03; proven by `tools/ac-proof`): the
//!   system's `GPU Engine` performance counters through the `PerfLib` V2 consumer API, which opens
//!   no process; the `MatchedExeFullPath` values under `HKCU\System\GameConfigStore\Children`,
//!   read only; `GetLastInputInfo`, `XInputGetState`'s packet number and whether a
//!   `Windows.Gaming.Input` raw game controller's reading changed, polls without content;
//!   the window's style, menu, title and the shell window; one WGC session on the candidate's
//!   window, on a thread and a WARP device of its own, that reads no frame.

mod attempt;
mod log;
mod process;
pub(crate) mod rule;
mod watch;

pub(crate) use watch::{Evidence, Proven, View};

use rule::BUCKETS;

/// The running time of one process's engines as the counters report it, summed per kind, in
/// 100 ns units since the engines' start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EngineTimes {
    /// Engines whose type starts with `3D` or `High Priority 3D`.
    pub three_d: u64,
    /// Engines whose type contains `decode`, without case.
    pub decode: u64,
}

/// The counters cannot be read at all: the query was refused, the read failed or the counter
/// set is missing. Distinct from a process without an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unavailable;

/// The `GPU Engine` counters of one process: one query per pid under evaluation.
pub(crate) trait GpuCounters: Send {
    /// The running times of `pid`'s engines now; `Ok(None)` when it has no instance.
    fn read(&mut self, pid: u32) -> Result<Option<EngineTimes>, Unavailable>;
    /// Closes `pid`'s query, if one is open; its next read opens it again.
    fn close(&mut self, pid: u32);
}

/// Where a cadence probe stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Probed {
    /// Its session still runs.
    Running,
    /// It ended: the arrivals per bucket.
    Counted([u32; BUCKETS]),
    /// It could not run, or none was started.
    Failed,
}

/// The cadence probe (G3): one WGC session on a thread of its own that counts frame arrivals.
pub(crate) trait CadenceProbe: Send {
    /// Starts counting the frames of window `hwnd`; returns at once, false when it could not
    /// start. A probe still running is dropped first.
    fn start(&mut self, hwnd: isize) -> bool;
    /// The probe's result without waiting; [`Probed::Counted`] once, after its session ended.
    fn collect(&mut self) -> Probed;
    /// Drops a running probe: its session ends without a result.
    fn cancel(&mut self);
}

/// What the evidence reads of the window in front for G0 (`Desk::front`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Front {
    pub maximized: bool,
    pub menu: bool,
    pub shell: bool,
}

/// The other reads of an evaluation: input, Windows' game list, the shell's full-screen state,
/// our own folder, the window's shape and title.
pub(crate) trait Desk: Send {
    /// Whether input arrived since the last call: the session's idle time is under a scan, or a
    /// controller's packet number changed.
    fn input(&mut self) -> bool;
    /// Whether Windows' own game list names the image `path`.
    fn known_to_windows(&mut self, path: &str) -> bool;
    /// Whether `hwnd` is the foreground window of an exclusive full-screen Direct3D program.
    fn exclusive(&mut self, hwnd: isize) -> bool;
    /// Whether `path` lies in our own install folder.
    fn own(&self, path: &str) -> bool;
    /// The G0 facts of the window `hwnd` in front: maximised, menu bar, the shell's window.
    fn front(&mut self, hwnd: isize) -> Front;
    /// The title of the window `hwnd`, read once when its process is proven, to name the game.
    fn title(&mut self, hwnd: isize) -> String;
}

/// The reads of [`Evidence`]: the platform's, or a test's fakes.
pub(crate) struct Signals {
    pub gpu: Box<dyn GpuCounters>,
    pub probe: Box<dyn CadenceProbe>,
    pub desk: Box<dyn Desk>,
}
