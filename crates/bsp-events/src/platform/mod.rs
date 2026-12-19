//! The Win32 calls of the GSI parts: filling the auth token from the system RNG and the
//! listener's wait on its two sockets. Steam's folder comes from the caller
//! (`gsi_config::find_config_dir`). The stats thread's wait on its folder is module `changes`,
//! its question to a game's history database module `sqlite`, and the folder Unity games keep
//! their data below module `folders`. The poll client's tests hold a closed port with module
//! `closed_port`.
#![expect(
    unsafe_code,
    reason = "Win32 calls for the RNG and the socket wait; each block is one documented call"
)]

mod changes;
#[cfg(test)]
mod closed_port;
mod folders;
mod sqlite;

use std::io;
use std::net::{TcpListener, TcpStream};
use std::os::windows::io::{AsRawSocket, RawSocket};
use std::ptr;
use std::time::Duration;

use windows_sys::Win32::Networking::WinSock::{
    POLLERR, POLLHUP, POLLNVAL, POLLRDNORM, SOCKET_ERROR, WSAGetLastError, WSAPOLLFD, WSAPoll,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};

pub(crate) use changes::{FolderChanges, StopSignal, Wake, wait};
#[cfg(test)]
pub(crate) use closed_port::ClosedPort;
pub(crate) use folders::local_low;
pub(crate) use sqlite::first_number;
#[cfg(test)]
pub(crate) use sqlite::run_script;

/// Fills `buf` from the system's preferred RNG.
pub(crate) fn fill_random(buf: &mut [u8]) -> io::Result<()> {
    let len = u32::try_from(buf.len()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: `buf` is writable for `len` bytes for the duration of the call; a null algorithm
    // handle is what BCRYPT_USE_SYSTEM_PREFERRED_RNG requires.
    let status = unsafe {
        BCryptGenRandom(ptr::null_mut(), buf.as_mut_ptr(), len, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("BCryptGenRandom failed with NTSTATUS {status:#010x}")))
    }
}

/// Waits at most `timeout` until `stream` can be read (bytes, the peer's end or an error) or
/// `wake` has a client waiting to be accepted (`WSAPoll` on both). True when `stream` can be
/// read; false when the time ran out or only `wake` is ready.
pub(crate) fn wait_readable(
    stream: &TcpStream,
    wake: &TcpListener,
    timeout: Duration,
) -> io::Result<bool> {
    let mut fds = [poll_fd(stream.as_raw_socket())?, poll_fd(wake.as_raw_socket())?];
    let count = u32::try_from(fds.len()).unwrap_or(0);
    let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: `fds` is a writable array of `count` initialised entries that outlives the call, and
    // both sockets stay open during it because they are borrowed.
    let ready = unsafe { WSAPoll(fds.as_mut_ptr(), count, millis) };
    if ready == SOCKET_ERROR {
        // SAFETY: no arguments; reads the calling thread's last Winsock error.
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    let [stream, _wake] = fds;
    Ok(stream.revents & (POLLRDNORM | POLLHUP | POLLERR | POLLNVAL) != 0)
}

fn poll_fd(socket: RawSocket) -> io::Result<WSAPOLLFD> {
    let fd = usize::try_from(socket).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    Ok(WSAPOLLFD { fd, events: POLLRDNORM, revents: 0 })
}
