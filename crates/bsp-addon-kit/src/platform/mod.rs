//! The kit's Win32 calls, each behind a safe function: the add-on's end of a view's section,
//! the placement of work threads and their priority. Nothing here touches another process's
//! memory or threads (rule `anticheat`).
#![expect(unsafe_code, reason = "Win32 section, priority and CPU set calls; one call per block")]

pub mod cpu;
pub mod section;

use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_PRIORITY_BELOW_NORMAL,
};

/// Below-normal priority for the calling thread. An add-on lowers its work threads, not its
/// process: a view's thread must run at the app's UI priority (`crate::threads`).
pub fn lower_thread_priority() -> windows::core::Result<()> {
    // SAFETY: no preconditions; the result is the calling thread's pseudo handle.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: the pseudo handle names the calling thread; no pointer is passed.
    unsafe { SetThreadPriority(thread, THREAD_PRIORITY_BELOW_NORMAL) }
}

/// Puts the calling thread into background processing mode for the rest of its life: its disk
/// reads go at very low I/O priority, so reading gigabytes of clips never holds up another
/// program's disk work \[docs: `SetThreadPriority`, `THREAD_MODE_BACKGROUND_BEGIN`\].
pub fn begin_background_mode() -> windows::core::Result<()> {
    // SAFETY: no preconditions; the result is the calling thread's pseudo handle.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: the pseudo handle names the calling thread, the only thread background mode takes.
    unsafe { SetThreadPriority(thread, THREAD_MODE_BACKGROUND_BEGIN) }
}
