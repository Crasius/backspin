//! The device's immediate context held by one thread for calls that belong together
//! ([`GpuDevice::hold`](super::GpuDevice::hold)).
//!
//! **Whoever holds it runs at normal priority** ([`Turn::among_others`]). The library's pictures are made on
//! threads one step below normal, on the device the window draws with. When such a thread got no
//! processor in the middle of its calls, the window stood for as long as the worker did: 2 to 4 waits of
//! more than 10 ms in 20 s on one full processor, the worst of 32 to 582 ms; none above 4 ms once the
//! holder went up \[measured\]. It is up for less than a millisecond at a time, 4 to 26 ms for the first
//! picture of a new decoder; everything else it does stays below.

use windows::Win32::Graphics::Direct3D11::ID3D11Multithread;

use super::Turn;

/// The device's immediate context, held by one thread until this drops (module doc).
pub struct Hold<'a> {
    section: &'a ID3D11Multithread,
    /// Goes after the section was left.
    _turn: Turn,
}

impl<'a> Hold<'a> {
    pub(super) fn of(section: &'a ID3D11Multithread) -> Self {
        let turn = Turn::among_others();
        // SAFETY: a valid interface; the drop leaves the section once, on this thread.
        unsafe { section.Enter() };
        Self { section, _turn: turn }
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        // SAFETY: `Hold::of` entered the section on this thread, which a `Hold` does not leave: its
        // `Turn` is not `Send`.
        unsafe { self.section.Leave() };
    }
}
