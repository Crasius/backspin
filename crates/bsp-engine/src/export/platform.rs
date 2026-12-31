//! What an export waits for in the system: its turn on a graphics card among all exports of all
//! processes ([`Line`]), and the event that ends such a wait ([`Event`]).
//!
//! The line is a named mutex: the system frees it when the process that has it dies, so an export
//! that crashed keeps no other waiting. It comes as abandoned then, which is as good as free: what
//! the dead one had on the card went with it. A mutex belongs to the thread that took it
//! \[docs: `ReleaseMutex`\], so a [`Line`] is not `Send`.
//!
//! All sessions of the PC share its cards, so the name is a global one. A mutex there takes no
//! privilege, unlike a shared memory \[docs: Kernel object namespaces\], but a right on it for the
//! others ([`ANYONE`]): by default it is its maker's alone.
#![expect(unsafe_code, reason = "a named mutex, an event and the wait on both")]

use std::io;
use std::marker::PhantomData;

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HLOCAL, LocalFree, WAIT_ABANDONED_0, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexExW, INFINITE, MUTEX_MODIFY_STATE, ReleaseMutex,
    SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForMultipleObjects,
};
use windows::core::{HSTRING, PCWSTR};

/// Who may stand in a line: whoever is signed in on this PC may wait in it and pass it on
/// (`SYNCHRONIZE` and `MUTEX_MODIFY_STATE`), and nobody may change that.
const ANYONE: &str = "D:P(A;;0x100001;;;AU)";

/// A handle that is closed when it drops.
#[derive(Debug)]
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed once, here.
        if let Err(error) = unsafe { CloseHandle(self.0) } {
            tracing::warn!(%error, "export: a handle stays open");
        }
    }
}

fn to_io(error: &windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(error.code().0)
}

/// An event that stays set.
#[derive(Debug)]
pub(crate) struct Event(Owned);

// SAFETY: the handle names a kernel object that any thread may set and wait on; it is closed once,
// by the last owner.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Event {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: no attributes and no name; the returned handle is owned by this value.
        let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) };
        event.map(|event| Self(Owned(event))).map_err(|error| to_io(&error))
    }

    pub(crate) fn set(&self) {
        // SAFETY: a live event of this value.
        if let Err(error) = unsafe { SetEvent(self.0.0) } {
            tracing::error!(%error, "export: a wait was not ended");
        }
    }

    /// Waits until it is set.
    #[cfg(test)]
    pub(crate) fn wait(&self) {
        // SAFETY: a live event of this value.
        let _is_set = unsafe { WaitForMultipleObjects(&[self.0.0], false, INFINITE) };
    }
}

/// The mutex `name`, made with the rights `rights` (in SDDL) when it is not there yet.
fn mutex(name: &str, rights: &str) -> io::Result<Owned> {
    let (name, rights) = (HSTRING::from(name), HSTRING::from(rights));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: a valid wide string that outlives the call; on success `descriptor` holds a descriptor
    // of `LocalAlloc`, freed below.
    let made = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &rights,
            SDDL_REVISION_1,
            &raw mut descriptor,
            None,
        )
    };
    made.map_err(|error| to_io(&error))?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let access = SYNCHRONIZATION_SYNCHRONIZE.0 | MUTEX_MODIFY_STATE.0;
    // SAFETY: the attributes, their descriptor and the name outlive the call; the mutex is not owned at
    // its creation.
    let mutex = unsafe { CreateMutexExW(Some(&raw const attributes), &name, 0, access) };
    // SAFETY: the descriptor came from the conversion above and is freed once.
    let _leaked_on_failure = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    mutex.map(Owned).map_err(|error| to_io(&error))
}

/// The turn on a card, passed on when it drops (module doc).
#[derive(Debug)]
pub(crate) struct Line {
    mutex: Owned,
    /// Bound to the thread that took it.
    _thread: PhantomData<*const ()>,
}

impl Line {
    /// Waits in the line `name` until it is this thread's turn; `None` when `ended` was set first.
    pub(crate) fn take(name: &str, ended: &Event) -> io::Result<Option<Self>> {
        let mutex = mutex(name, ANYONE)?;
        // The event first: of two that are set the wait names the lower one.
        let handles = [ended.0.0, mutex.0];
        // SAFETY: both handles are live for the length of the call.
        let woken = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if woken == WAIT_OBJECT_0 {
            Ok(None)
        } else if woken.0 == WAIT_OBJECT_0.0 + 1 || woken.0 == WAIT_ABANDONED_0.0 + 1 {
            Ok(Some(Self { mutex, _thread: PhantomData }))
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        // SAFETY: this thread took the mutex in `take` and releases it once.
        if let Err(error) = unsafe { ReleaseMutex(self.mutex.0) } {
            tracing::warn!(%error, "export: the card's line moves on with the process's end");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;

    use windows::Win32::Foundation::WAIT_TIMEOUT;
    use windows::Win32::System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject};

    use super::*;

    /// A line of this test's own, named as a card's is.
    fn line_of_test(test: &str) -> String {
        format!("Global\\BackspinExportTest-{test}-{}", std::process::id())
    }

    /// Another process has the line until it dies; it runs this same test.
    #[test]
    fn a_line_moves_on_when_the_process_that_has_it_is_killed() {
        const NAME: &str = "BSP_TEST_LINE";
        if let Ok(name) = std::env::var(NAME) {
            let _line = Line::take(&name, &Event::new().unwrap()).unwrap().unwrap();
            println!("\nhas it");
            // Until it is killed.
            let _nothing = std::io::stdin().read(&mut [0]);
            return;
        }
        let name = &line_of_test("killed");
        let mut other = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("export::platform::tests::a_line_moves_on_when_the_process_that_has_it_is_killed")
            .env(NAME, name)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .unwrap();
        let said = BufReader::new(other.stdout.take().unwrap()).lines();
        assert!(said.map(Result::unwrap).any(|line| line == "has it"), "it ended before");
        let same = mutex(name, ANYONE).unwrap();
        // SAFETY: a live handle for the length of the call.
        assert_eq!(unsafe { WaitForSingleObject(same.0, 0) }, WAIT_TIMEOUT, "the other has it");
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(Line::take(name, &Event::new().unwrap()).unwrap().is_some());
    }

    #[test]
    fn a_line_that_nobody_may_join_is_an_error_and_no_turn() {
        let name = &line_of_test("closed");
        let _closed = mutex(name, "D:P").unwrap();
        let error = Line::take(name, &Event::new().unwrap()).unwrap_err();
        assert_eq!(error.raw_os_error().map(|code| code & 0xffff), Some(5), "{error}");
    }

    #[test]
    fn the_next_in_line_comes_when_the_one_before_is_done_or_gone_and_none_after_its_end() {
        let name = &line_of_test("next");
        let ended = &Event::new().unwrap();
        for is_abandoned in [false, true] {
            let (has, line_is_taken) = mpsc::channel();
            let (ends, ending) = mpsc::channel::<()>();
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    let line = Line::take(name, ended).unwrap().unwrap();
                    has.send(()).unwrap();
                    let _is_ended = ending.recv();
                    if is_abandoned {
                        // As a crash: the thread ends and the mutex was never released.
                        let _held = std::mem::ManuallyDrop::new(line);
                    }
                });
                line_is_taken.recv().unwrap();
                let (waits, waited) = mpsc::channel();
                scope.spawn(move || waits.send(Line::take(name, ended).unwrap().is_some()));
                assert!(waited.try_recv().is_err(), "one at a time");
                drop(ends);
                assert!(waited.recv().unwrap(), "abandoned: {is_abandoned}");
            });
        }
        let line = Line::take(name, ended).unwrap();
        ended.set();
        std::thread::scope(|scope| {
            let late = scope.spawn(|| Line::take(name, ended).unwrap().is_none());
            assert!(late.join().unwrap(), "the wait is ended while another has the turn");
        });
        assert!(line.is_some());
    }
}
