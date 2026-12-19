//! The server end of a stream's data pipe (`crate::data`): one instance of a named pipe
//! in byte mode with **blocking** I/O, handed out as a [`File`] so the serving thread reads and
//! writes it with `std::io`.
//!
//! - **Blocking, not overlapped.** One thread owns the instance and does one thing at a time:
//!   read a request, write its answer. It ends when the client closes its end (the read fails).
//! - **The control pipe's security.** The user-only descriptor of [`PipeSecurity`], the first
//!   instance created exclusively and remote clients rejected, so another user can neither
//!   read a clip's bytes nor take the one instance before the app.
//! - **A small pipe buffer** (64 KiB): a reader that already waits gets a write's bytes copied
//!   straight into its buffer; the pipe's own buffer only holds what no reader waits for.

use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};

use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::core::PCWSTR;

use super::{PipeSecurity, current_user_sid, to_io, wide};

/// The pipe's own buffer in each direction (module doc).
const BUFFER_BYTES: u32 = 64 * 1024;

/// The one server instance of the data pipe `name`; fails when the name is taken.
pub(crate) fn listen(name: &str) -> io::Result<File> {
    let security = PipeSecurity::for_user(&current_user_sid()?)?;
    let attributes = security.attributes();
    let name = wide(name);
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: the name is NUL-terminated and, like the attributes and the descriptor they point
    // to, outlives the call.
    let raw = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            mode,
            1,
            BUFFER_BYTES,
            BUFFER_BYTES,
            0,
            Some(&raw const attributes),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a handle this call just created and nothing else owns; the file closes it
    // once.
    Ok(unsafe { File::from_raw_handle(raw.0) })
}

/// Blocks until a client opened the instance `pipe`.
pub(crate) fn accept(pipe: &File) -> io::Result<()> {
    let handle = HANDLE(pipe.as_raw_handle());
    // SAFETY: the handle is the live server instance `pipe` owns; without an OVERLAPPED the call
    // blocks and writes nothing of ours.
    match unsafe { ConnectNamedPipe(handle, None) } {
        Ok(()) => Ok(()),
        // The client connected between the create and this call.
        Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
        Err(error) => Err(to_io(&error)),
    }
}
