//! The Win32 side of the transport: owned handles and events, named pipe instances with
//! overlapped I/O, the pipe's security descriptor and the single-instance mutex. Every unsafe
//! call of the crate lives here behind a safe function; raw handles never leave the module.
#![expect(unsafe_code, reason = "Win32 pipe, event, token and mutex calls; one call per block")]

mod data_pipe;
mod handle;
mod mutex;
mod pipe;
mod security;

pub(crate) use data_pipe::{accept as accept_data, listen as listen_data};
pub(crate) use handle::{Event, EventReset, wait_any};
pub(crate) use mutex::NamedMutex;
pub(crate) use pipe::{Connect, Instance, Open, Pipe, ReadEnd, WriteEnd, is_name_taken};
pub(crate) use security::{PipeSecurity, current_user_name, current_user_sid, pipe_owner_sid};

/// A Win32 error as an `io::Error` that keeps its code, so `ErrorKind` (`NotFound`,
/// `PermissionDenied`) works for callers.
fn to_io(error: &windows::core::Error) -> std::io::Error {
    match windows::Win32::Foundation::WIN32_ERROR::from_error(error) {
        Some(code) => std::io::Error::from_raw_os_error(code.0.cast_signed()),
        None => std::io::Error::other(error.message()),
    }
}

/// `text` as a NUL-terminated UTF-16 string for a `PCWSTR` parameter.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
