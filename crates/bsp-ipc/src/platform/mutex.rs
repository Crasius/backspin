//! A named mutex as an "already running" marker.

use std::io;

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::PCWSTR;

use super::handle::OwnedHandle;
use super::{to_io, wide};

/// Holds the mutex while it lives; the system removes it with the last handle, also when the
/// process dies.
#[derive(Debug)]
pub(crate) struct NamedMutex {
    _held: OwnedHandle,
}

impl NamedMutex {
    /// The mutex when this call created it, `None` when it existed already.
    pub(crate) fn create_new(name: &str) -> io::Result<Option<Self>> {
        let name = wide(name);
        // SAFETY: the name is NUL-terminated and outlives the call; default security, not owned.
        let created = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) };
        // SAFETY: reads this thread's last error, which CreateMutexW sets on success as well.
        let last = unsafe { GetLastError() };
        match created {
            Ok(raw) => {
                let handle = OwnedHandle::new(raw);
                Ok((last != ERROR_ALREADY_EXISTS).then_some(Self { _held: handle }))
            }
            // The mutex exists with rights we lack: an instance of ours runs elevated.
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(None),
            Err(e) => Err(to_io(&e)),
        }
    }
}
