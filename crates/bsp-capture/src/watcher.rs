//! The game watcher: which games run, which of their windows to capture and which game is in
//! front (step 1 of the pipeline in `docs/architecture.md`). Every game counts: the
//! catalog's and the ones the user added by executable, any other once its process proved to
//! be one (`crate::evidence`). Which running game holds the capture is the engine's rule, never
//! the watcher's.
//!
//! - **Cadence.** The caller drives it with its clock: [`GameWatcher::scan_all`] scans at most
//!   once per [`SCAN_INTERVAL`] and returns at once otherwise; a new catalog
//!   ([`GameWatcher::set_catalog`]) makes the next call scan, which compares against the set
//!   before (`crate::running`, The set across scans). It has no thread, timer or hook of its own,
//!   so the idle recorder wakes only when the caller does (PL-07).
//! - **Running games** (pure, `crate::running`). Every game with a window, whatever is in front:
//!   its sighting carries how it was found ([`GameSighting::found`]).
//!   [`GameWatcher::scan_all`] returns a [`WatchEvent::GameGone`] per game that lost its last
//!   window and a [`WatchEvent::GameSeen`] per game new or retargeted (its window, monitor or
//!   elevation changed); it never displaces one game by another. A process of a remembered found
//!   game that ended with a missed check is one [`WatchEvent::CheckMissed`] (`crate::evidence`,
//!   Misses). Logs name a game by its id, never by a window title (rule `desktop`, Processes).
//! - **Candidates** (pure, `candidate`). Each window's process claims a game
//!   (`discovery::classify`). A listed or added game counts with any window, windowed or not. A
//!   remembered found game (store or evidence) counts once its process passed its check at this
//!   start (`crate::evidence`, Start check), unless the watcher already runs it. A new store
//!   game, a program Windows' game list names and an unknown program count once the evidence
//!   proved their process (the rule), with any window of it from then on. A detected game seen
//!   before keeps the windows of its process, so focusing a browser does not drop it, and keeps
//!   its identity and name from its first sighting, so a title that changes is the same game. A
//!   new store game whose folder names a remembered game is that game: its executable joins it.
//! - **Focus** ([`GameWatcher::focus`]). Which running game owns the foreground window: one
//!   `GetForegroundWindow` and one `GetWindowThreadProcessId` (no process handle, no message to
//!   any window, no hook; rule `anticheat`, AC-03), the process mapped to a game through the
//!   processes of the last [`GameWatcher::scan_all`], so a second process of a game is that game
//!   and a process that scan did not see is none until the next scan. The caller polls it as
//!   often as it decides; it reads nothing else. The read goes through a [`FocusSource`], which a
//!   caller may replace ([`GameWatcher::with_focus`]): tests script it and never read the real
//!   foreground.
//! - **What it reads** (rule `anticheat`, AC-02, AC-03). The foreground window and the visible,
//!   uncloaked, unowned top-level windows that are not tool windows (`EnumWindows`), each with its
//!   process id, monitor, size and minimised state. For the foreground window only: whether its
//!   client area covers its monitor's rectangle, and while it does, its title (a plain read of
//!   the window's caption; `GetWindowTextW` sends the game no message). For each new process id
//!   the image path from the kernel's process table (`SystemProcessIdInformation`), which opens no
//!   handle; only where that call fails, through a `PROCESS_QUERY_LIMITED_INFORMATION` handle that
//!   is opened, read and closed at once (`platform::process`). No hooks, no `SetWinEventHook`, no
//!   module or thread walks, no file of the game, nothing else of the process.
//! - **Name cache.** Image paths are cached by process id. A process id leaves the cache in the
//!   first scan that finds no window of it, so a reused id is read again; one that is reused within
//!   a single scan interval and owns a window at once keeps the old path until its windows go.
//! - **Denied queries.** When the process table gives no path and even the limited query is
//!   denied, the process runs with higher rights than the recorder (elevated or protected; that
//!   this is elevation for a game is \[untested\]).
//!   The file name then comes from the system's process list (a Toolhelp process snapshot, which
//!   opens no process), without a path, so only the catalog, a remembered game and the evidence
//!   can claim it; the sighting carries `elevated`, which the engine shows as
//!   [`HealthIssue::GameElevated`]. The watcher never asks for more rights.
//! - **Switched off** (pure, `switched_off_in`). A remembered game the user does not record is
//!   never a candidate, but each scan notes the one that owns a window, the foreground one first
//!   ([`GameWatcher::switched_off`]): the recorder's tray offers "Record `<name>`" while it runs,
//!   the only way back for a game switched off. It reads nothing more than the
//!   candidates.
//! - **Process scope** (pure, `in_scope`; [`GameWatcher::only_processes`]). The recorder's watcher
//!   considers every process. A watcher limited to some processes drops every other window
//!   before the full-screen hold, the evidence, the candidates and the switched-off note, so a
//!   game beside them is never sighted and never read: the engine's end-to-end check limits it to
//!   the window process it started, as a run that saw the whole desktop would record any game
//!   running beside it. The evidence runs for the processes in scope, so a platform test
//!   walks it through on its own window.
//! - **Evidence** (`crate::evidence`). Each scan the evidence steps every process in scope and
//!   hands the proven ones to the candidates; it starts nothing on its own clock.
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::path::PathBuf;

use bsp_model::game::{
    DetectedGame, Detection, Discovery, GameCatalog, GameId, GameProfile, GameStore,
};
use bsp_model::stats::HealthIssue;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::discovery::{self, Claim, FullScreenHold};
use crate::evidence::{Evidence, Proven, View};
use crate::platform::desktop::{self, Desktop};
use crate::platform::evidence_signals;
use crate::running::RunningSet;

/// How often [`GameWatcher::scan_all`] scans (our own choice within 1 to 2 s).
pub const SCAN_INTERVAL: TimeSpan = TimeSpan::from_millis(1500);

/// A game with the window to capture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameSighting {
    pub game: GameId,
    pub pid: u32,
    /// The top-level window to capture (`CaptureTarget::Window`).
    pub hwnd: isize,
    /// The monitor that window is on (`CaptureTarget::Monitor`, the fallback).
    pub monitor: isize,
    /// The limited process query was denied (module doc, Denied queries).
    pub elevated: bool,
    /// How the game was found when no built-in profile names it; `None` for those.
    pub detected: Option<Detection>,
}

impl GameSighting {
    /// The health issue the sighting raises (PL-09).
    pub fn health_issue(&self) -> Option<HealthIssue> {
        self.elevated.then_some(HealthIssue::GameElevated)
    }

    /// How the game was found: `None` for a built-in profile, else its detection's way.
    pub fn found(&self) -> Option<Discovery> {
        self.detected.as_ref().map(|d| d.found)
    }
}

/// A change in what the watcher sees, of one game (module doc, Running games).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    /// A game appeared, or its window, monitor or elevation changed.
    GameSeen(GameSighting),
    /// The game has no window any more.
    GameGone { game: GameId, pid: u32 },
    /// A process of the remembered found game ended without passing its check, although a
    /// check ran to its end in front: one strike (`crate::evidence`, Misses).
    CheckMissed { game: GameId },
}

/// Where [`GameWatcher::focus`] reads the process that owns the foreground window (module doc,
/// Focus). The watcher's own reads the desktop; a test sets a script, so no test reads the real
/// foreground. A closure over the poll's time is one.
pub trait FocusSource: Send {
    /// The process that owns the foreground window at `now`; `None` when no window is in front.
    fn foreground_process(&mut self, now: Timestamp) -> Option<u32>;
}

impl<F: FnMut(Timestamp) -> Option<u32> + Send> FocusSource for F {
    fn foreground_process(&mut self, now: Timestamp) -> Option<u32> {
        self(now)
    }
}

/// The desktop's foreground window (module doc, Focus).
struct DesktopFocus;

impl FocusSource for DesktopFocus {
    fn foreground_process(&mut self, _now: Timestamp) -> Option<u32> {
        desktop::foreground_process()
    }
}

/// One eligible top-level window of a scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub monitor: isize,
    /// Width times height of the window rectangle, in pixels.
    pub area: u64,
    pub foreground: bool,
    pub minimized: bool,
    /// The foreground window's client area covers its monitor (always false for the others).
    pub full_screen: bool,
}

/// What the scan knows about the executable of a process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProcessImage {
    /// The image path, read through the limited query.
    Queried(String),
    /// The limited query was denied; the file name from the process list, when it was there.
    Denied(Option<String>),
    /// The process ended, or the query failed for another reason.
    Unknown,
}

impl ProcessImage {
    pub(crate) fn file_name(&self) -> Option<&str> {
        match self {
            Self::Queried(path) => path.rsplit(['\\', '/']).next(),
            Self::Denied(Some(name)) => Some(name),
            Self::Denied(None) | Self::Unknown => None,
        }
    }

    pub(crate) fn path(&self) -> Option<&str> {
        match self {
            Self::Queried(path) => Some(path),
            Self::Denied(_) | Self::Unknown => None,
        }
    }
}

/// One scan's view of the desktop.
pub(crate) struct Scan<'a> {
    pub windows: &'a [WindowInfo],
    pub images: &'a HashMap<u32, ProcessImage>,
    /// The foreground window's title while it covers its monitor, else empty.
    pub title: &'a str,
    /// The foreground window that held full screen in this scan and the one before.
    pub held: Option<isize>,
    /// The processes the evidence proved games (`crate::evidence`).
    pub proven: &'a [Proven],
}

impl Scan<'_> {
    /// The name a new game found by evidence in `window` gets: its title when it was proven,
    /// else the title the scan read, else none.
    pub(crate) fn title_of(&self, window: &WindowInfo) -> &str {
        let proven = self.proven.iter().find(|p| p.pid == window.pid);
        match proven.map(|p| p.title.as_str()).filter(|title| !title.is_empty()) {
            Some(title) => title,
            None if window.foreground => self.title,
            None => "",
        }
    }
}

/// Why a window's process is a candidate (module doc, Candidates).
#[derive(Clone, Copy)]
pub(crate) enum Pick<'a> {
    Listed(&'a GameProfile),
    Remembered(&'a DetectedGame),
    /// A detected game seen before keeps its windows.
    Stays(&'a GameSighting),
    NewStore {
        store: GameStore,
        folder: &'a str,
    },
    NewEvidence,
}

/// The sighting of `window` as the game `pick` names it: a listed or remembered game under its
/// id, a kept one as before, a new store game under the remembered game its folder names, any
/// other new one under a fresh detected id; `title` names a new game found by evidence.
pub(crate) fn sighting_of(
    catalog: &GameCatalog,
    title: &str,
    window: &WindowInfo,
    image: &ProcessImage,
    pick: Pick<'_>,
) -> GameSighting {
    let exe = image.file_name().unwrap_or_default();
    let detection =
        |name: &str, found| Detection { name: name.to_owned(), found, executable: exe.to_owned() };
    let (game, detected) = match pick {
        Pick::Listed(game) => (game.id.clone(), None),
        Pick::Remembered(game) => (game.id.clone(), Some(detection(&game.name, game.found))),
        Pick::Stays(current) => (current.game.clone(), current.detected.clone()),
        Pick::NewStore { store, folder } => match catalog.detected_named(folder) {
            Some(game) => (game.id.clone(), Some(detection(&game.name, game.found))),
            None => {
                (catalog.new_detected_id(folder), Some(detection(folder, Discovery::Store(store))))
            }
        },
        Pick::NewEvidence => {
            let base = discovery::stem_base(exe);
            let name = DetectedGame::name_from(title).unwrap_or_else(|| base.to_owned());
            (catalog.new_detected_id(base), Some(detection(&name, Discovery::Evidence)))
        }
    };
    GameSighting {
        game,
        pid: window.pid,
        hwnd: window.hwnd,
        monitor: window.monitor,
        elevated: matches!(image, ProcessImage::Denied(_)),
        detected,
    }
}

/// Whether the window `w` is a candidate, and why (module doc, Candidates). A detected game
/// seen before (`current`) keeps the windows of its process; `proven` holds the processes the
/// evidence proved games.
pub(crate) fn candidate<'a>(
    catalog: &'a GameCatalog,
    w: &WindowInfo,
    image: &'a ProcessImage,
    current: Option<&'a GameSighting>,
    proven: &[Proven],
) -> Option<Pick<'a>> {
    let runs = current.is_some_and(|c| c.pid == w.pid);
    let stays = current.filter(|c| c.pid == w.pid && c.detected.is_some()).map(Pick::Stays);
    let proven = proven.iter().any(|p| p.pid == w.pid);
    match discovery::classify(catalog, image.file_name()?, image.path()) {
        Claim::Listed(game) => Some(Pick::Listed(game)),
        Claim::Remembered(game) => {
            let passed = game.found == Discovery::Added || runs || proven;
            passed.then_some(Pick::Remembered(game))
        }
        Claim::Off(_) => None,
        Claim::Store { store, folder } => {
            stays.or_else(|| proven.then_some(Pick::NewStore { store, folder }))
        }
        Claim::Unknown => stays.or_else(|| proven.then_some(Pick::NewEvidence)),
    }
}

/// The remembered game the user switched off that owns a window of the scan, the foreground
/// window's first (module doc, Switched off).
pub(crate) fn switched_off_in(catalog: &GameCatalog, scan: &Scan<'_>) -> Option<GameId> {
    let off = |w: &WindowInfo| {
        let image = scan.images.get(&w.pid)?;
        let claim = discovery::classify(catalog, image.file_name()?, image.path());
        if let Claim::Off(game) = claim { Some((w.foreground, &game.id)) } else { None }
    };
    let found = scan.windows.iter().filter_map(off).max_by_key(|(foreground, _)| *foreground);
    found.map(|(_, game)| game.clone())
}

/// The windows the watcher considers (module doc, Process scope): all of `windows`, or with
/// `processes` only theirs, copied into `kept`.
pub(crate) fn in_scope<'a>(
    windows: &'a [WindowInfo],
    processes: Option<&[u32]>,
    kept: &'a mut Vec<WindowInfo>,
) -> &'a [WindowInfo] {
    let Some(processes) = processes else { return windows };
    kept.clear();
    kept.extend(windows.iter().filter(|w| processes.contains(&w.pid)));
    kept
}

/// Finds the running games; see the module doc.
pub struct GameWatcher {
    catalog: GameCatalog,
    desktop: Desktop,
    next_scan: Option<Timestamp>,
    hold: FullScreenHold,
    /// The switched-off game the last scan saw (module doc, Switched off).
    switched_off: Option<GameId>,
    /// The processes it considers; `None` is every process (module doc, Process scope).
    processes: Option<Vec<u32>>,
    /// The scan's windows of those processes, reused across scans.
    kept: Vec<WindowInfo>,
    /// The running games [`GameWatcher::scan_all`] found and their processes (module doc,
    /// Running games).
    running: RunningSet,
    /// Where [`GameWatcher::focus`] reads the foreground (module doc, Focus).
    focus: Box<dyn FocusSource>,
    /// The evidence of the candidates and the start checks (module doc, Evidence).
    evidence: Evidence,
}

impl GameWatcher {
    pub fn new(catalog: GameCatalog) -> Self {
        Self {
            catalog,
            desktop: Desktop::new(),
            next_scan: None,
            hold: FullScreenHold::default(),
            switched_off: None,
            processes: None,
            kept: Vec::new(),
            running: RunningSet::default(),
            focus: Box::new(DesktopFocus),
            evidence: Evidence::new(evidence_signals(), None),
        }
    }

    /// The watcher with [`GameWatcher::focus`] reading `source` in place of the desktop's
    /// foreground window (module doc, Focus).
    #[must_use]
    pub fn with_focus(mut self, source: Box<dyn FocusSource>) -> Self {
        self.focus = source;
        self
    }

    /// The watcher limited to the windows of `processes`; `None` keeps every process (module
    /// doc, Process scope).
    #[must_use]
    pub fn only_processes(mut self, processes: Option<Vec<u32>>) -> Self {
        self.processes = processes;
        self
    }

    /// The watcher writing the evidence's decision log into `folder` (module doc, Evidence);
    /// without it nothing is written.
    #[must_use]
    pub fn with_evidence_log(mut self, folder: PathBuf) -> Self {
        self.evidence.log_to(folder);
        self
    }

    /// The watcher reading the evidence through `signals` (a platform test's spies).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_signals(mut self, signals: crate::evidence::Signals) -> Self {
        self.evidence = Evidence::new(signals, None);
        self
    }

    /// The processes it considers; `None` is every process.
    pub fn processes(&self) -> Option<&[u32]> {
        self.processes.as_deref()
    }

    /// Takes a new catalog (the detected games or their switches changed); the next call scans
    /// with it, keeps its set and reports only what changed: a game the new catalog switched off
    /// or no longer holds is gone (`crate::running`, The set across scans).
    pub fn set_catalog(&mut self, catalog: GameCatalog) {
        self.running.catalog_changed(&self.catalog, &catalog);
        self.evidence.catalog_changed();
        self.catalog = catalog;
        self.next_scan = None;
        self.switched_off = None;
    }

    /// Whether a scan is due at `now` (module doc, Cadence); when it is, the next one is due
    /// [`SCAN_INTERVAL`] later.
    fn due(&mut self, now: Timestamp) -> bool {
        if self.next_scan.is_some_and(|due| now < due) {
            return false;
        }
        self.next_scan = Some(now + SCAN_INTERVAL);
        true
    }

    /// Scans when [`SCAN_INTERVAL`] has passed since the last scan (the first call always scans)
    /// and returns how the set of running games changed (module doc, Running games): a
    /// [`WatchEvent::GameGone`] per game without a window now, a [`WatchEvent::GameSeen`] per
    /// game new or retargeted, a [`WatchEvent::CheckMissed`] per process of a remembered game that
    /// ended with a missed check. Empty when no scan was due or nothing changed.
    pub fn scan_all(&mut self, now: Timestamp) -> Vec<WatchEvent> {
        if !self.due(now) {
            return Vec::new();
        }
        let seen = self.desktop.scan();
        let windows = in_scope(seen.windows, self.processes.as_deref(), &mut self.kept);
        let full_screen = windows.iter().find(|w| w.foreground && w.full_screen);
        let held = self.hold.observe(full_screen.map(|w| w.hwnd));
        let mut scan = Scan { windows, images: seen.images, title: seen.title, held, proven: &[] };
        self.switched_off = switched_off_in(&self.catalog, &scan);
        let view = View {
            now,
            catalog: &self.catalog,
            scan: &scan,
            overlays: seen.overlays,
            running: self.running.games(),
        };
        scan.proven = self.evidence.observe(&view);
        let mut events = self.running.apply(&self.catalog, &scan);
        let missed = self.evidence.take_missed().into_iter();
        events.extend(missed.map(|game| WatchEvent::CheckMissed { game }));
        events
    }

    /// The running game that owns the foreground window now (module doc, Focus): one read of
    /// the focus source, mapped through the processes of the last [`GameWatcher::scan_all`]. A
    /// process that scan did not see is no game until the next scan.
    pub fn focus(&mut self, now: Timestamp) -> Option<GameId> {
        let pid = self.focus.foreground_process(now)?;
        self.running.game_of(pid)
    }

    /// The running games the last [`GameWatcher::scan_all`] found.
    pub fn running(&self) -> &[GameSighting] {
        self.running.games()
    }

    /// The remembered game the user switched off that has a window in the last scan (module
    /// doc, Switched off).
    pub fn switched_off(&self) -> Option<&GameId> {
        self.switched_off.as_ref()
    }
}

#[cfg(test)]
#[path = "watcher_tests.rs"]
mod tests;
