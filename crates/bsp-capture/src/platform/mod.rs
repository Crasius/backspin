//! The Windows calls of the crate, each behind a safe function: the desktop scan and the window
//! state (`desktop`), the limited process query and the process-list fallback (`process`), the
//! Windows.Graphics.Capture session (`wgc`), its display's colour mode (`colour`) and
//! Windows' event when that changes (`display`), and the reads of the game evidence
//! (`crate::evidence`): the `GPU Engine` counters (`gpu`), the cadence probe (`probe`), and input,
//! Windows' game list and our own folder (`signals`); and the same reads put together for one
//! running-programs listing (`programs`, `crate::programs`). Nothing outside this folder calls Win32,
//! COM or the Windows Runtime (rule `rust`, RS-DONT-03).
#![expect(
    unsafe_code,
    reason = "Win32 and COM interop for window discovery and WGC; each block is one documented call"
)]

pub(crate) mod colour;
pub(crate) mod desktop;
pub(crate) mod display;
pub(crate) mod gpu;
pub(crate) mod probe;
pub(crate) mod process;
pub(crate) mod programs;
pub(crate) mod signals;
pub(crate) mod wgc;

#[cfg(test)]
mod walkthrough_tests;

use crate::evidence::Signals;

/// The evidence's reads on this PC; each opens nothing until its first use.
pub(crate) fn evidence_signals() -> Signals {
    Signals {
        gpu: Box::new(gpu::PerfCounters::default()),
        probe: Box::new(probe::WgcProbe::default()),
        desk: Box::new(signals::PlatformDesk::new()),
    }
}
