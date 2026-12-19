//! The stats thread's wait (`crate::stats_files`, The watch): on a change notification of one
//! folder (`FindFirstChangeNotificationW`) and a stop event (`CreateEventW`), with
//! `WaitForMultipleObjects`, so an idle thread sleeps until the game writes a file or the
//! recorder stops it.
//!
//! The notification watches the folder itself, not its subfolders, for a file created, renamed or
//! deleted and for a file's last write. Windows opens the folder for it with every share mode, so
//! the game's own writes, renames and deletes never wait for it (rule `anticheat`: no process, no
//! memory, only the folder the game writes for the player).
#![expect(
    unsafe_code,
    reason = "Win32 calls for the change notification, the stop event and the wait; each block is \
              one documented call"
)]

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    HANDLE, INVALID_HANDLE_VALUE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

/// A manual-reset event that stays set once set: the stop of a thread that waits with [`wait`].
#[derive(Debug)]
pub(crate) struct StopSignal(OwnedHandle);

impl StopSignal {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: null security attributes and a null name make an unnamed event with default
        // security; the call reads no other memory.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `event` is a fresh event handle this value alone owns from here on.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event) }))
    }

    /// Sets the signal. `SetEvent` fails only on a handle that is no event, and this one owns
    /// its event until it drops, so there is no failure to report.
    pub(crate) fn set(&self) {
        // SAFETY: the handle is this value's own open event.
        unsafe { SetEvent(self.handle()) };
    }

    /// Whether the signal was set (a wait of no time on it).
    pub(crate) fn is_set(&self) -> bool {
        // SAFETY: the handle is this value's own open event; a zero timeout returns at once.
        unsafe { WaitForSingleObject(self.handle(), 0) == WAIT_OBJECT_0 }
    }

    fn handle(&self) -> HANDLE {
        self.0.as_raw_handle()
    }
}

/// A change notification on one folder (module doc); closed when dropped.
#[derive(Debug)]
pub(crate) struct FolderChanges(HANDLE);

impl FolderChanges {
    /// Starts watching `folder`; an error when it is no folder that can be watched.
    pub(crate) fn open(folder: &Path) -> io::Result<Self> {
        let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: `path` is a NUL-terminated UTF-16 string that outlives the call.
        let handle = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, filter) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    /// Watches for the next change after one was signalled. Call it before the folder is
    /// listed, so a change during the listing signals again.
    pub(crate) fn rearm(&self) -> io::Result<()> {
        // SAFETY: the handle is this value's own open change notification.
        if unsafe { FindNextChangeNotification(self.0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for FolderChanges {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own open change notification, closed only here.
        unsafe { FindCloseChangeNotification(self.0) };
    }
}

/// Why [`wait`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wake {
    /// The stop signal is set; it wins over a change signalled at the same time.
    Stop,
    /// The folder changed.
    Changed,
    /// The time ran out.
    TimedOut,
}

/// Waits until `stop` is set, `changes` signals a change of its folder, or `timeout` runs out;
/// without a timeout, as long as neither comes.
pub(crate) fn wait(
    stop: &StopSignal,
    changes: Option<&FolderChanges>,
    timeout: Option<Duration>,
) -> io::Result<Wake> {
    let handles: Vec<HANDLE> =
        [Some(stop.handle()), changes.map(|changes| changes.0)].into_iter().flatten().collect();
    let count = u32::try_from(handles.len()).unwrap_or(1);
    // A finite wait stays below INFINITE, which would wait for ever.
    let longest = INFINITE - 1;
    let millis = timeout.map_or(INFINITE, |timeout| {
        u32::try_from(timeout.as_millis()).map_or(longest, |millis| millis.min(longest))
    });
    // SAFETY: `handles` holds `count` open handles, the borrowed stop event and change
    // notification, which outlive the call.
    let woke = unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, millis) };
    match woke {
        WAIT_OBJECT_0 => Ok(Wake::Stop),
        WAIT_TIMEOUT => Ok(Wake::TimedOut),
        WAIT_FAILED => Err(io::Error::last_os_error()),
        other if other == WAIT_OBJECT_0 + 1 && changes.is_some() => Ok(Wake::Changed),
        other => Err(io::Error::other(format!("WaitForMultipleObjects returned {other:#x}"))),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    /// A fresh, empty folder for one test; removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("bsp-events-{}-{name}", std::process::id()));
            if path.exists() {
                fs::remove_dir_all(&path).unwrap();
            }
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _left_for_the_os = fs::remove_dir_all(&self.0);
        }
    }

    /// The idle wait's own time: the timeout path under test, never a wait for a change.
    const SHORT: Option<Duration> = Some(Duration::from_millis(50));
    /// A hang guard only: every change below is made before its wait starts.
    const LONG: Option<Duration> = Some(Duration::from_secs(10));

    /// Takes every change the folder has recorded up to now, so the next wait sees only what
    /// comes after. A wait of no time asks without waiting; the file calls before it returned
    /// after Windows recorded their changes, so nothing of theirs comes later.
    fn drain(stop: &StopSignal, changes: &FolderChanges) {
        for _ in 0..8 {
            changes.rearm().unwrap();
            if wait(stop, Some(changes), Some(Duration::ZERO)).unwrap() == Wake::TimedOut {
                return;
            }
        }
        panic!("the folder kept signalling changes nobody made");
    }

    /// An idle folder lets the wait run out; a file created in it ends the wait, and so does a
    /// write to a file after a rearm; a stop ends it before a change, and a missing folder
    /// cannot be watched.
    #[test]
    fn a_wait_ends_on_a_change_in_the_folder_a_stop_or_its_time() {
        let dir = TempDir::new("changes");
        let stop = StopSignal::new().unwrap();
        let changes = FolderChanges::open(&dir.0).unwrap();
        assert_eq!(wait(&stop, Some(&changes), SHORT).unwrap(), Wake::TimedOut, "idle");

        fs::write(dir.0.join("1.run"), "10\n").unwrap();
        assert_eq!(wait(&stop, Some(&changes), LONG).unwrap(), Wake::Changed, "a new file");
        // The new file's write can signal apart from its creation; take both first, so the
        // next wake is the write's after the rearm.
        drain(&stop, &changes);
        fs::write(dir.0.join("1.run"), "11\n").unwrap();
        assert_eq!(wait(&stop, Some(&changes), LONG).unwrap(), Wake::Changed, "a write");

        assert!(!stop.is_set());
        stop.set();
        assert!(stop.is_set());
        assert_eq!(wait(&stop, Some(&changes), None).unwrap(), Wake::Stop, "the stop wins");
        assert_eq!(wait(&stop, None, None).unwrap(), Wake::Stop, "no folder");
        assert!(FolderChanges::open(&dir.0.join("missing")).is_err());
    }
}
