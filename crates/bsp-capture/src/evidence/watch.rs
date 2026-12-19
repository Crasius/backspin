//! The evidence of every process with a window across scans (`crate::evidence` module doc): which
//! row each process is judged as, what each scan shows of its windows, and which processes are
//! proven and which missed. The state machine of one process is `super::process`.

use std::collections::HashMap;
use std::path::PathBuf;

use bsp_model::game::{Discovery, GameCatalog, GameId};
use bsp_model::time::Timestamp;

use super::Signals;
use super::process::{Ctx, Process, Row, Scene, Sight};
use crate::discovery::{self, Claim};
use crate::watcher::{GameSighting, ProcessImage, Scan, WindowInfo};

/// A process the evidence proved a game in this scan's state, with the title its window had
/// then (empty for a start check), which names a new game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Proven {
    pub pid: u32,
    pub title: String,
}

/// The evidence of every process with a window (module doc).
pub(crate) struct Evidence {
    signals: Signals,
    processes: HashMap<u32, Process>,
    /// The processes proven at the last scan, handed to the scan.
    proven: Vec<Proven>,
    /// The remembered games whose process ended with a miss, until taken.
    missed: Vec<GameId>,
    /// The scans so far: the retry ladder counts them.
    scans: u64,
    /// One process's windows in the current scan, reused.
    hwnds: Vec<isize>,
    /// The scan's window indices grouped by process, in the order of each process's first
    /// window, reused.
    order: Vec<usize>,
    /// The process whose attempt runs the probe (`super::process::Ctx::probe_owner`).
    probe_owner: Option<u32>,
    /// The decision log's folder; none writes nothing.
    log: Option<PathBuf>,
}

/// One scan as the evidence sees it.
pub(crate) struct View<'a, 'b> {
    pub now: Timestamp,
    pub catalog: &'a GameCatalog,
    pub scan: &'a Scan<'b>,
    pub overlays: &'a [u32],
    /// The running games of the scan before.
    pub running: &'a [GameSighting],
}

impl Evidence {
    pub(crate) fn new(signals: Signals, log: Option<PathBuf>) -> Self {
        Self {
            signals,
            processes: HashMap::new(),
            proven: Vec::new(),
            missed: Vec::new(),
            scans: 0,
            hwnds: Vec::new(),
            order: Vec::new(),
            probe_owner: None,
            log,
        }
    }

    /// The decision log goes to `folder`.
    pub(crate) fn log_to(&mut self, folder: PathBuf) {
        self.log = Some(folder);
    }

    /// A new catalog: every process is classified again at the next scan.
    pub(crate) fn catalog_changed(&mut self) {
        for process in self.processes.values_mut() {
            process.catalog_changed();
        }
    }

    /// The remembered games whose process ended with a miss since the last call.
    pub(crate) fn take_missed(&mut self) -> Vec<GameId> {
        std::mem::take(&mut self.missed)
    }

    /// Takes one scan; returns the proven processes (module doc).
    pub(crate) fn observe(&mut self, view: &View<'_, '_>) -> &[Proven] {
        self.scans += 1;
        self.proven.clear();
        let windows = view.scan.windows;
        let log = self.log.as_deref();
        let mut ctx = Ctx { signals: &mut self.signals, log, probe_owner: &mut self.probe_owner };
        group_by_process(windows, &mut self.order);
        let mut at = 0;
        while let Some(&first) = self.order.get(at) {
            let Some(w) = windows.get(first) else { break };
            let image = view.scan.images.get(&w.pid);
            let process = self.processes.entry(w.pid).or_insert_with(|| Process::new(w.pid));
            if process.needs_row()
                && let Some(row) = row_of(view.catalog, image)
            {
                process.set_row(row, &mut ctx);
            }
            self.hwnds.clear();
            let mut sight = Sight::default();
            while let Some(own) = self.order.get(at).and_then(|&i| windows.get(i)) {
                if own.pid != w.pid {
                    break;
                }
                at += 1;
                self.hwnds.push(own.hwnd);
                sight.shown |= !own.minimized;
                if own.foreground {
                    sight.front = Some(own.hwnd);
                    sight.held = view.scan.held == Some(own.hwnd);
                }
            }
            let scene = Scene {
                scan: self.scans,
                now: view.now,
                beside: view.running.iter().any(|g| g.pid != w.pid),
                runs: view.running.iter().any(|g| g.pid == w.pid),
                overlay: view.overlays.contains(&w.pid),
                exe: image.and_then(ProcessImage::file_name).unwrap_or_default(),
                path: image.and_then(ProcessImage::path),
            };
            process.scan(sight, &self.hwnds, &scene, &mut ctx);
            if process.proven() {
                self.proven.push(Proven { pid: w.pid, title: process.title().to_owned() });
            }
        }
        let (scans, missed) = (self.scans, &mut self.missed);
        self.processes.retain(|_, process| {
            if process.seen() == scans {
                return true;
            }
            if let Some(game) = process.missed() {
                missed.push(game.clone());
            }
            // A process that vanished mid-attempt leaves no query or probe open.
            process.vanish(&mut ctx);
            false
        });
        &self.proven
    }
}

/// The indices of `windows` into `order`, grouped by process: the processes in the order of their
/// first window, each one's windows in scan order. One pass and one sort per scan, no pass per process.
fn group_by_process(windows: &[WindowInfo], order: &mut Vec<usize>) {
    order.clear();
    order.extend(0..windows.len());
    let mut first: HashMap<u32, usize> = HashMap::with_capacity(windows.len());
    for (i, w) in windows.iter().enumerate() {
        first.entry(w.pid).or_insert(i);
    }
    let key = |i: usize| windows.get(i).and_then(|w| first.get(&w.pid)).copied();
    order.sort_unstable_by_key(|&i| (key(i).unwrap_or(usize::MAX), i));
}

/// What the process with `image` is judged as under `catalog` (`super::process::Row`); `None`
/// while its image is not known (the query failed and is retried).
fn row_of(catalog: &GameCatalog, image: Option<&ProcessImage>) -> Option<Row> {
    let image = image?;
    let exe = image.file_name()?;
    Some(match discovery::classify(catalog, exe, image.path()) {
        Claim::Listed(_) | Claim::Off(_) => Row::Exempt,
        Claim::Remembered(game) if game.found == Discovery::Added => Row::Exempt,
        Claim::Remembered(game) => Row::Remembered { game: game.id.clone(), judged: game.judged },
        Claim::Store { .. } => Row::Store,
        Claim::Unknown => Row::Unknown,
    })
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
