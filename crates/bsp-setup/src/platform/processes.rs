//! The programs of an install, found and ended through the Restart Manager, the tool Windows
//! gives installers for exactly this: a session names files, [`holders`] lists the processes
//! that hold them (a running program holds its own image), and [`end`] shuts those down, forced
//! after the Restart Manager's own wait. No handle to another process is opened here (rule
//! `anticheat`, RL016); the Restart Manager does that inside Windows' own code.
//!
//! [`post_close`] is the graceful close: `WM_CLOSE` to each top-level window of the process, so a
//! window that stands in front of the right one does not keep it (`taskkill` without `/F` asks a single
//! window, the first visible one). The recorder's hidden window takes it as the tray's Quit
//! (`bsp_recorder` `platform::window`), the app's as its close box.

use std::io;
use std::path::Path;

use windows::Win32::Foundation::{
    ERROR_MORE_DATA, ERROR_SUCCESS, HWND, LPARAM, WIN32_ERROR, WPARAM,
};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmForceShutdown, RmGetList,
    RmRegisterResources, RmShutdown, RmStartSession,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

use super::wide_path;

fn check(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status.0.cast_signed()))
    }
}

/// A Restart Manager session over some files; ended on drop.
struct Session {
    handle: u32,
}

impl Session {
    fn over(files: &[&Path]) -> io::Result<Self> {
        let mut handle = 0_u32;
        let mut key = [0_u16; CCH_RM_SESSION_KEY as usize + 1];
        // SAFETY: `handle` is a valid local; `key` has the CCH_RM_SESSION_KEY + 1 characters the
        // call writes.
        check(unsafe { RmStartSession(&raw mut handle, None, PWSTR(key.as_mut_ptr())) })?;
        let session = Self { handle };
        let names: Vec<Vec<u16>> = files.iter().map(|file| wide_path(file)).collect();
        let pointers: Vec<PCWSTR> = names.iter().map(|name| PCWSTR(name.as_ptr())).collect();
        // SAFETY: every pointer names a NUL-terminated path in `names`, which outlives the call.
        check(unsafe { RmRegisterResources(session.handle, Some(&pointers), None, None) })?;
        Ok(session)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the handle came from RmStartSession and is ended once.
        let _ended_with_the_process = unsafe { RmEndSession(self.handle) };
    }
}

/// The ids of the processes that hold `file`.
pub fn holders(file: &Path) -> io::Result<Vec<u32>> {
    let session = Session::over(&[file])?;
    let mut infos: Vec<RM_PROCESS_INFO> = Vec::new();
    loop {
        let (mut needed, mut reasons) = (0_u32, 0_u32);
        let mut count = u32::try_from(infos.len()).unwrap_or(0);
        let buffer = if infos.is_empty() { None } else { Some(infos.as_mut_ptr()) };
        // SAFETY: `buffer` is `count` writable entries or none; the counts are valid locals.
        let status = unsafe {
            RmGetList(session.handle, &raw mut needed, &raw mut count, buffer, &raw mut reasons)
        };
        if status == ERROR_MORE_DATA {
            infos = vec![RM_PROCESS_INFO::default(); usize::try_from(needed).unwrap_or(0)];
            continue;
        }
        check(status)?;
        let filled = usize::try_from(count).unwrap_or(0);
        return Ok(infos.iter().take(filled).map(|info| info.Process.dwProcessId).collect());
    }
}

/// Ends every process that holds one of `files`.
pub fn end(files: &[&Path]) -> io::Result<()> {
    let session = Session::over(files)?;
    // SAFETY: the session is open; no status callback.
    check(unsafe { RmShutdown(session.handle, RmForceShutdown.0.cast_unsigned(), None) })
}

/// Posts `WM_CLOSE` to every top-level window of the process `pid`.
pub fn post_close(pid: u32) -> io::Result<()> {
    let mut found = Found { pid, windows: Vec::new() };
    // SAFETY: the callback only reads its window and writes `found`, which outlives the call.
    let walked =
        unsafe { EnumWindows(Some(collect), LPARAM(std::ptr::from_mut(&mut found) as isize)) };
    walked.map_err(io::Error::other)?;
    for window in found.windows {
        // SAFETY: posting a message to a window handle that may have closed meanwhile only fails.
        let _closed_meanwhile =
            unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    Ok(())
}

/// The windows of one process.
struct Found {
    pid: u32,
    windows: Vec<HWND>,
}

unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    let mut owner = 0_u32;
    // SAFETY: `owner` is a valid local; a stale handle only yields 0.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut owner)) };
    // SAFETY: `data` is the `Found` that `post_close` passed and holds borrowed for the walk.
    let found = unsafe { &mut *(data.0 as *mut Found) };
    if owner == found.pid {
        found.windows.push(window);
    }
    BOOL::from(true)
}
