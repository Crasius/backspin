//! The programs that draw with the GPU right now, for the app's "Add a game" list ("Running
//! now"): the user picks the game from them instead of hunting its `.exe` in a file dialog.
//!
//! - **What is listed** (pure, `pick`). A process whose `GPU Engine` 3D running time advances
//!   between two reads [`SETTLE`] apart (the engine kinds of `platform::gpu`, `3D` and
//!   `High Priority 3D`) and that has a top-level window of its own with a title, minimised or
//!   not, so a GPU helper without a window (a browser's GPU process) drops out. Left out: the
//!   shell's process and programs of our own install folder (the evidence's stage 0,
//!   `crate::evidence`), and a process whose image path is unknown (`AddGame` needs it). One row
//!   per program file: of several processes of one file the one that drew the most counts. No
//!   program name decides anything. The games already on the user's list are the app's
//!   to leave out.
//! - **Order.** By the 3D running time that passed between the two reads, the most first, so the
//!   game is on top; then by name.
//! - **Name.** The title of the process's largest titled window, else the file stem.
//! - **When.** Only when the caller asks ([`running_programs`]): no timer, no polling. The call
//!   blocks for [`SETTLE`] between its two reads, so it runs on a worker thread of the caller's,
//!   never on a pipeline thread.
//! - **What it reads** (rule `anticheat`, AC-02, AC-03; the same calls as the watcher and the
//!   evidence, which `tools/ac-proof` proves): the watcher's desktop scan (`EnumWindows` and each
//!   window's own state, the image path from the kernel's process table, the limited open only
//!   where that fails), each listed window's title (`GetWindowTextW`, no message), the shell's
//!   window (`GetShellWindow`) and its process, and the `GPU Engine` counters through `PerfLib`
//!   V2, one query per windowed process, closed at the end. No other process is opened.
//! - **Counters unavailable.** A process whose counters cannot be read is not listed; when none
//!   can, the list is empty, and "Choose a program file…" stays the way in.

use std::time::Duration;

use crate::platform;

/// The time between the two counter reads (our own number: a game draws many frames in it, an
/// idle window none).
pub const SETTLE: Duration = Duration::from_secs(1);

/// One program that draws with the GPU now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningProgram {
    /// The full path of its program file.
    pub path: String,
    /// Its largest titled window's title, else its file stem.
    pub name: String,
    /// The 3D running time that passed between the two reads, in 100 ns.
    pub three_d: u64,
}

/// One top-level window of the desktop scan with what the listing needs of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Windowed {
    pub pid: u32,
    /// The image path of its process.
    pub path: String,
    pub title: String,
    /// Width times height of the window rectangle, in pixels.
    pub area: u64,
}

/// The reads of one listing: the platform's, or a test's fakes.
pub(crate) trait ProgramReads {
    /// The eligible top-level windows of the watcher's scan whose process's image path is known.
    fn windows(&mut self) -> Vec<Windowed>;
    /// The process of the shell's window, if there is one.
    fn shell(&mut self) -> Option<u32>;
    /// Whether `path` lies in our own install folder.
    fn own(&self, path: &str) -> bool;
    /// The 3D running time of `pid`'s engines now; `None` without an instance or a counter.
    fn three_d(&mut self, pid: u32) -> Option<u64>;
    /// Waits [`SETTLE`] between the two reads.
    fn settle(&mut self);
}

/// The programs that draw with the GPU now (module doc). Blocks for [`SETTLE`]: call it on a
/// worker thread.
pub fn running_programs() -> Vec<RunningProgram> {
    list(&mut platform::programs::PlatformPrograms::new())
}

/// One listing through `reads` (module doc).
pub(crate) fn list(reads: &mut dyn ProgramReads) -> Vec<RunningProgram> {
    let shell = reads.shell();
    let mut windows = reads.windows();
    windows.retain(|w| Some(w.pid) != shell && !w.title.trim().is_empty() && !reads.own(&w.path));
    let mut pids: Vec<u32> = windows.iter().map(|w| w.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    let before: Vec<(u32, u64)> =
        pids.iter().filter_map(|&pid| reads.three_d(pid).map(|t| (pid, t))).collect();
    if before.is_empty() {
        return Vec::new();
    }
    reads.settle();
    let deltas: Vec<(u32, u64)> = before
        .iter()
        .filter_map(|&(pid, first)| {
            let now = reads.three_d(pid)?;
            (now > first).then(|| (pid, now - first))
        })
        .collect();
    pick(&windows, &deltas)
}

/// The listed programs from the titled windows `windows` and the 3D deltas of their processes
/// (module doc, What is listed, Order and Name).
pub(crate) fn pick(windows: &[Windowed], deltas: &[(u32, u64)]) -> Vec<RunningProgram> {
    let mut programs: Vec<RunningProgram> = Vec::new();
    for &(pid, three_d) in deltas {
        let own = windows.iter().filter(|w| w.pid == pid);
        let Some(largest) = own.max_by_key(|w| w.area) else { continue };
        let name = named(largest);
        let same = programs.iter_mut().find(|p| p.path.eq_ignore_ascii_case(&largest.path));
        match same {
            Some(program) if program.three_d >= three_d => {}
            Some(program) => {
                *program = RunningProgram { path: largest.path.clone(), name, three_d }
            }
            None => programs.push(RunningProgram { path: largest.path.clone(), name, three_d }),
        }
    }
    programs.sort_by(|a, b| b.three_d.cmp(&a.three_d).then_with(|| a.name.cmp(&b.name)));
    programs
}

/// The window's title, trimmed, else its program's file stem.
fn named(window: &Windowed) -> String {
    let title = window.title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    let file = window.path.rsplit(['\\', '/']).next().unwrap_or_default();
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.to_owned()
}

#[cfg(test)]
#[path = "programs_tests.rs"]
mod tests;
