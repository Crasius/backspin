//! The platform's reads of one running-programs listing (`crate::programs`, What it reads): the
//! watcher's desktop scan with each window's title, the shell's process, our own folder and the
//! `GPU Engine` counters, all through the calls the watcher and the evidence already make.

use crate::evidence::{Desk, GpuCounters};
use crate::programs::{ProgramReads, SETTLE, Windowed};
use crate::watcher::ProcessImage;

use super::desktop::{self, Desktop};
use super::gpu::PerfCounters;
use super::signals::PlatformDesk;

/// The reads of one listing; the counter queries close when it drops.
pub(crate) struct PlatformPrograms {
    desktop: Desktop,
    desk: PlatformDesk,
    gpu: PerfCounters,
}

impl PlatformPrograms {
    pub(crate) fn new() -> Self {
        Self { desktop: Desktop::new(), desk: PlatformDesk::new(), gpu: PerfCounters::default() }
    }
}

impl ProgramReads for PlatformPrograms {
    fn windows(&mut self) -> Vec<Windowed> {
        let seen = self.desktop.scan();
        seen.windows
            .iter()
            .filter_map(|window| {
                let Some(ProcessImage::Queried(path)) = seen.images.get(&window.pid) else {
                    return None;
                };
                Some(Windowed {
                    pid: window.pid,
                    path: path.clone(),
                    title: desktop::title_of(window.hwnd),
                    area: window.area,
                })
            })
            .collect()
    }

    fn shell(&mut self) -> Option<u32> {
        desktop::shell_process()
    }

    fn own(&self, path: &str) -> bool {
        self.desk.own(path)
    }

    fn three_d(&mut self, pid: u32) -> Option<u64> {
        self.gpu.read(pid).ok().flatten().map(|times| times.three_d)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the caller's worker thread owns this thread for the listing (crate::programs, When)"
    )]
    fn settle(&mut self) {
        std::thread::sleep(SETTLE);
    }
}
