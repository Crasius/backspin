//! The app's end of a view's section: the mapping and the two events the app creates for a view,
//! and the thread that sleeps on "a paint list is out". The only unsafe code of the view host; the
//! hand-over itself is safe code in `bsp_addon::section`.
//!
//! - **Names.** The section and its events are named from a token of 128 random bits
//!   (`super::super::platform::random_token`), carried to the add-on by `OpenView` only.
//! - **Security.** They take the default descriptor of the app's process token (the user, the
//!   system and the administrators), not the pipes' user-only one. Only those can open them, and
//!   a program of the same user is no boundary anyway.
//! - **The view's side in the tests.** Creating a section or an event under a name that exists
//!   opens the existing one, so the tests' view attaches with `Attached` (built for the tests
//!   only) through the same calls.
#![expect(unsafe_code, reason = "Win32 section and event calls; one call per block")]

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use bsp_addon::section::{self, LEN, Shared};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

use super::Transport;

/// How long the waker sleeps before it looks whether its view closed (our own).
const LOOK_MS: u32 = 250;

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(std::iter::once(0)).collect()
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call that returned `handle` just created or opened it and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn event(name: &str) -> io::Result<OwnedHandle> {
    let name = wide(name);
    // SAFETY: the name is NUL-terminated and outlives the call; no security attributes; an
    // auto-reset event that starts unset.
    owned(unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) })
}

fn set(event: &OwnedHandle) {
    // SAFETY: `event` is a live event handle its owner holds for the call.
    let _set = unsafe { SetEvent(event.as_raw_handle()) };
}

/// A view's section in this process's memory.
struct Mapped {
    base: NonNull<u8>,
    _mapping: OwnedHandle,
}

// SAFETY: the mapping is process-wide memory that lives as long as `Mapped`; every access goes
// through `Shared`, whose words are atomics and whose copies are bounds-checked, so moving the
// owner to another thread changes nothing about them.
unsafe impl Send for Mapped {}

impl Mapped {
    fn create(name: &str) -> io::Result<Self> {
        let name = wide(name);
        let size = u64::try_from(LEN).unwrap_or(u64::MAX);
        let (high, low) = ((size >> 32) as u32, (size & 0xFFFF_FFFF) as u32);
        // SAFETY: the name is NUL-terminated and outlives the call; no file and no security
        // attributes: a section of `LEN` bytes backed by the paging file.
        let mapping = owned(unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                high,
                low,
                name.as_ptr(),
            )
        })?;
        // SAFETY: `mapping` is the live section of `LEN` bytes just created or opened.
        let view =
            unsafe { MapViewOfFile(mapping.as_raw_handle(), FILE_MAP_ALL_ACCESS, 0, 0, LEN) };
        let base = NonNull::new(view.Value.cast::<u8>()).ok_or_else(io::Error::last_os_error)?;
        Ok(Self { base, _mapping: mapping })
    }
}

impl Shared for Mapped {
    fn word(&self, index: usize) -> &AtomicU64 {
        assert!(index < 8, "the section has eight words");
        #[expect(clippy::cast_ptr_alignment, reason = "a mapping starts on a page boundary")]
        let word = self.base.as_ptr().wrapping_add(index * 8).cast::<AtomicU64>();
        // SAFETY: the mapping is `LEN` bytes, page-aligned, readable and writable for the life of
        // `self`; word `index` lies in its first 64 bytes, and both processes touch it only as an
        // atomic.
        unsafe { &*word }
    }

    fn copy_out(&self, at: usize, out: &mut [u8]) {
        assert!(at.checked_add(out.len()).is_some_and(|end| end <= LEN), "inside the section");
        let from = self.base.as_ptr().wrapping_add(at);
        // SAFETY: the range was just checked to lie inside the mapping, and `out` is ours alone.
        // The view may write these bytes meanwhile; the caller throws such a copy away
        // (`bsp_addon::section`, Nobody waits), and the check judges the copy.
        unsafe { std::ptr::copy_nonoverlapping(from, out.as_mut_ptr(), out.len()) }
    }

    fn copy_in(&self, at: usize, bytes: &[u8]) {
        assert!(at.checked_add(bytes.len()).is_some_and(|end| end <= LEN), "inside the section");
        let to = self.base.as_ptr().wrapping_add(at);
        // SAFETY: the range was just checked to lie inside the mapping, and `bytes` is not part
        // of it.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len()) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        let view = MEMORY_MAPPED_VIEW_ADDRESS { Value: self.base.as_ptr().cast() };
        // SAFETY: `view` is the address `MapViewOfFile` returned and nothing borrows it any more.
        let _unmapped = unsafe { UnmapViewOfFile(view) };
    }
}

/// The section transport: the view runs in an add-on's program.
pub struct Hosted {
    mapped: Mapped,
    frame: OwnedHandle,
    closed: Arc<AtomicBool>,
    /// The newest list's serial the waker last woke the app for (the tests' "no wake is on its
    /// way", [`Transport::wake_pending`]), held while it wakes, so a look never falls between
    /// the wake and the serial.
    #[cfg(test)]
    woken: Arc<std::sync::Mutex<u64>>,
}

impl Hosted {
    /// Creates the section and the events of the view `token` and starts its waker, which calls
    /// `wake` whenever the view put a paint list out (the app asks egui for a repaint).
    pub fn create(token: &str, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let [section, frame, paint] = section::names(token);
        let (mapped, frame, paint) = (Mapped::create(&section)?, event(&frame)?, event(&paint)?);
        let closed = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&closed);
        // The tests' waker reads the newest serial through a mapping of its own.
        #[cfg(test)]
        let (woken, seen) = (Arc::new(std::sync::Mutex::new(0)), Mapped::create(&section)?);
        #[cfg(test)]
        let told = Arc::clone(&woken);
        std::thread::Builder::new().name("view-waker".to_owned()).spawn(move || {
            while !done.load(Ordering::Acquire) {
                // SAFETY: `paint` is a live event handle this thread owns.
                if unsafe { WaitForSingleObject(paint.as_raw_handle(), LOOK_MS) } == 0 {
                    #[cfg(test)]
                    let mut woken = told.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    #[cfg(test)]
                    let newest = section::newest_paint(&seen);
                    wake();
                    #[cfg(test)]
                    {
                        *woken = newest;
                    }
                }
            }
        })?;
        Ok(Self {
            mapped,
            frame,
            closed,
            #[cfg(test)]
            woken,
        })
    }
}

impl Transport for Hosted {
    fn send(&mut self, frame_in: &[u8]) {
        if section::write_frame(&self.mapped, frame_in) {
            set(&self.frame);
        }
    }

    fn newest(&self) -> u64 {
        section::newest_paint(&self.mapped)
    }

    fn take(&mut self, holds: u64, out: &mut Vec<u8>) -> Option<u64> {
        section::read_paint(&self.mapped, holds, out)
    }

    #[cfg(test)]
    fn wake_pending(&self) -> bool {
        let woken = self.woken.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        section::newest_paint(&self.mapped) > *woken
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
    }
}

/// The view's end of a section the app created, for the tests' view runner (module doc).
#[cfg(test)]
pub struct Attached {
    mapped: Mapped,
    frame: OwnedHandle,
    paint: OwnedHandle,
    /// Told each time a wake brought no new frame-in and the wait goes on.
    woke_for_nothing: Option<std::sync::mpsc::Sender<()>>,
}

#[cfg(test)]
impl Attached {
    pub fn open(token: &str) -> io::Result<Self> {
        let [section, frame, paint] = section::names(token);
        let (mapped, frame, paint) = (Mapped::create(&section)?, event(&frame)?, event(&paint)?);
        Ok(Self { mapped, frame, paint, woke_for_nothing: None })
    }

    /// Tells `told` each time [`Self::next_frame`] woke for no new frame-in and waits again.
    pub fn tell_wakes_for_nothing(&mut self, told: std::sync::mpsc::Sender<()>) {
        self.woke_for_nothing = Some(told);
    }

    /// Waits for a frame-in above `last` and copies the newest one into `out`; `None` once none
    /// came for `ms`.
    ///
    /// A wake is not a new frame-in: the event is set per frame-in, and this reads the newest
    /// one, so the wake of a frame-in that an earlier read already took is still pending, and a
    /// read can find the app in the middle of its next write. Both wait again. (Taken as "no
    /// frame-in came", such a wake ended the walkthroughs' view while the app still sent to it:
    /// the view never answered again, whenever two frame-ins fell around one read.)
    pub fn next_frame(&self, last: u64, ms: u32, out: &mut Vec<u8>) -> Option<u64> {
        loop {
            // SAFETY: `frame` is a live event handle `self` owns.
            let woken = unsafe { WaitForSingleObject(self.frame.as_raw_handle(), ms) } == 0;
            let read = section::read_frame(&self.mapped, last, out);
            if read.is_some() || !woken {
                return read;
            }
            if let Some(told) = &self.woke_for_nothing {
                // A test that stopped listening only drops it.
                let _test_ended = told.send(());
            }
        }
    }

    /// Puts paint list `serial` out and wakes the app.
    pub fn put(&self, serial: u64, list: &[u8]) {
        if section::write_paint(&self.mapped, serial, list) {
            set(&self.paint);
        }
    }
}

#[cfg(test)]
#[path = "platform_tests.rs"]
mod tests;
