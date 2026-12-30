//! What an export waits for in the system: its turn on a graphics card among all exports of all
//! processes ([`Line`]), and the event that ends such a wait ([`Event`]).
//!
//! The line is a named mutex: the system frees it when the process that has it dies, so an export
//! that crashed keeps no other waiting. It comes as abandoned then, which is as good as free: what
//! the dead one had on the card went with it. A mutex belongs to the thread that took it
//! \[docs: `ReleaseMutex`\], so a [`Line`] is not `Send`.
#![expect(unsafe_code, reason = "a named mutex, an event and the wait on both")]

use std::io;
use std::marker::PhantomData;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED_0, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, ReleaseMutex, SetEvent, WaitForMultipleObjects,
};
use windows::core::{HSTRING, PCWSTR};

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
        let name = HSTRING::from(name);
        // SAFETY: the name is a valid wide string that outlives the call; default security, not
        // owned at its creation.
        let mutex = unsafe { CreateMutexW(None, false, &name) }.map_err(|error| to_io(&error))?;
        let mutex = Owned(mutex);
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
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn the_next_in_line_comes_when_the_one_before_is_done_or_gone_and_none_after_its_end() {
        let name = &format!("Local\\BackspinExportLineTest-{}", std::process::id());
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
