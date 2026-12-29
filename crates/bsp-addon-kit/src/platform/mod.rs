//! The kit's Win32 calls, each behind a safe function: the add-on's end of a view's section,
//! the word to the app that the control pipe is served, the placement of work threads and their
//! priority, the process of the window in front and the export worker's process. Nothing here
//! touches another process's memory or threads (rule `anticheat`).
#![expect(
    unsafe_code,
    reason = "Win32 section, priority, CPU set and window calls; one call per block"
)]

pub mod cpu;
#[cfg(feature = "pages")]
pub mod section;
pub mod window;
pub mod worker;

use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    EVENT_MODIFY_STATE, GetCurrentThread, OpenEventW, SetEvent, SetThreadPriority,
    THREAD_MODE_BACKGROUND_BEGIN, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows::core::PCWSTR;

/// Tells an app that waits for this program that its control pipe `pipe` is served. The app
/// creates the event `Local\<the pipe's own name>.ready` before it looks for the pipe
/// (`bsp-app`, `addons::platform::Ready`, builds the same name); without it no app waits.
pub fn announce_served(pipe: &str) {
    let name = pipe.rsplit('\\').next().unwrap_or(pipe);
    let name: Vec<u16> = format!("Local\\{name}.ready").encode_utf16().chain([0]).collect();
    // SAFETY: the name is NUL-terminated and outlives the call.
    let opened = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) };
    let Ok(event) = opened else { return };
    // SAFETY: the call that returned `event` just opened it and nothing else owns it.
    let event = unsafe { OwnedHandle::from_raw_handle(event.0) };
    // SAFETY: `event` is a live event handle this function owns.
    let _set = unsafe { SetEvent(HANDLE(event.as_raw_handle())) };
}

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
