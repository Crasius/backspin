//! The add-on's end of a view's section: the mapping the app created, opened by name, and the two
//! events. Everything else of the hand-over is safe code in `bsp_addon::section` over [`Shared`].

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::ptr::NonNull;
use std::sync::atomic::AtomicU64;

use bsp_addon::section::{LEN, Shared, names};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Memory::{
    FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
    UnmapViewOfFile,
};
use windows::Win32::System::Threading::{
    EVENT_MODIFY_STATE, INFINITE, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent,
    WaitForSingleObject,
};
use windows::core::PCWSTR;

/// A view's section, mapped into this process.
pub struct Section {
    base: NonNull<u8>,
    _mapping: OwnedHandle,
    frame: OwnedHandle,
    paint: OwnedHandle,
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(std::iter::once(0)).collect()
}

fn owned(handle: windows::core::Result<HANDLE>) -> io::Result<OwnedHandle> {
    let handle = handle.map_err(|error| io::Error::other(error.message()))?;
    // SAFETY: the call that returned `handle` just opened it and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

fn event(name: &str) -> io::Result<OwnedHandle> {
    let name = wide(name);
    let access = EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE;
    // SAFETY: the name is NUL-terminated and outlives the call.
    owned(unsafe { OpenEventW(access, false, PCWSTR(name.as_ptr())) })
}

impl Section {
    /// Opens the section and the events the app created for `token`.
    pub fn open(token: &str) -> io::Result<Self> {
        let [section, frame, paint] = names(token);
        let name = wide(&section);
        // SAFETY: the name is NUL-terminated and outlives the call.
        let mapping = owned(unsafe {
            OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(name.as_ptr()))
        })?;
        // SAFETY: `mapping` is a live section handle; the call maps `LEN` bytes of it and
        // returns a null address when the section is smaller.
        let view = unsafe {
            MapViewOfFile(HANDLE(mapping.as_raw_handle()), FILE_MAP_ALL_ACCESS, 0, 0, LEN)
        };
        let base = NonNull::new(view.Value.cast::<u8>()).ok_or_else(io::Error::last_os_error)?;
        Ok(Self { base, _mapping: mapping, frame: event(&frame)?, paint: event(&paint)? })
    }

    /// Blocks until the app signalled a frame-in or a [`Waker`] woke this section's thread; whether
    /// the wait worked.
    pub fn wait_frame(&self) -> bool {
        // SAFETY: `frame` is a live event handle this section owns.
        let woke = unsafe { WaitForSingleObject(HANDLE(self.frame.as_raw_handle()), INFINITE) };
        woke == WAIT_OBJECT_0
    }

    /// Another thread's end of [`Section::wait_frame`].
    pub fn waker(&self) -> io::Result<Waker> {
        self.frame.try_clone().map(Waker)
    }

    /// Tells the app a paint list is out.
    pub fn signal_paint(&self) {
        // SAFETY: `paint` is a live event handle this section owns.
        let _app_gone = unsafe { SetEvent(HANDLE(self.paint.as_raw_handle())) };
    }
}

/// Wakes the thread in [`Section::wait_frame`] through the frame event itself, which keeps the
/// signal until that thread waits.
pub struct Waker(OwnedHandle);

impl Waker {
    pub fn wake(&self) {
        // SAFETY: the handle is a live event handle this waker owns.
        let _signalled = unsafe { SetEvent(HANDLE(self.0.as_raw_handle())) };
    }
}

impl Shared for Section {
    fn word(&self, index: usize) -> &AtomicU64 {
        assert!(index < 8, "the section has eight words");
        #[expect(clippy::cast_ptr_alignment, reason = "a mapping starts on a page boundary")]
        let word = self.base.as_ptr().wrapping_add(index * 8).cast::<AtomicU64>();
        // SAFETY: the mapping is `LEN` bytes, page-aligned, readable and writable for the
        // life of `self`; word `index` lies in its first 64 bytes, and both processes touch
        // it only as an atomic.
        unsafe { &*word }
    }

    fn copy_out(&self, at: usize, out: &mut [u8]) {
        assert!(at.checked_add(out.len()).is_some_and(|end| end <= LEN), "inside the section");
        let from = self.base.as_ptr().wrapping_add(at);
        // SAFETY: the range was just checked to lie inside the mapping, and `out` is ours
        // alone. The other process may write these bytes meanwhile; the caller throws such a
        // copy away (`bsp_addon::section`, Nobody waits).
        unsafe { std::ptr::copy_nonoverlapping(from, out.as_mut_ptr(), out.len()) }
    }

    fn copy_in(&self, at: usize, bytes: &[u8]) {
        assert!(at.checked_add(bytes.len()).is_some_and(|end| end <= LEN), "inside the section");
        let to = self.base.as_ptr().wrapping_add(at);
        // SAFETY: the range was just checked to lie inside the mapping, and `bytes` is not
        // part of it.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len()) }
    }
}

impl Drop for Section {
    fn drop(&mut self) {
        let view = MEMORY_MAPPED_VIEW_ADDRESS { Value: self.base.as_ptr().cast() };
        // SAFETY: `view` is the address `MapViewOfFile` returned and nothing borrows it any
        // more.
        let _unmapped = unsafe { UnmapViewOfFile(view) };
    }
}
