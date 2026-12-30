//! A connection that is given up from another thread ([`hang_up`]).

use std::net::{Shutdown, TcpStream};
use std::os::windows::io::AsRawSocket as _;
use std::ptr;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::CancelIoEx;

/// Closes `socket` in both directions and ends every read and write that waits on it, also in other
/// threads and over another handle of it (`TcpStream::try_clone`).
///
/// `shutdown` alone ends only those that begin after it: Windows leaves one that waits already where
/// it is until the other end says something or closes too, or its own time is over \[measured: a
/// `recv` and a `send` to a silent peer ran on to their time limit; with `CancelIoEx` they ended
/// within 0.2 ms, and none ran on in 50,000 hang-ups around the moment a call began\].
pub fn hang_up(socket: &TcpStream) {
    // It fails only for one that is closed already.
    let _closed = socket.shutdown(Shutdown::Both);
    let Ok(handle) = usize::try_from(socket.as_raw_socket()) else { return };
    // SAFETY: the socket is open during the call, for it is borrowed. Without an `OVERLAPPED` the call
    // reads no memory of ours; it only marks what waits on the socket as cancelled.
    // It fails when nothing waited.
    let _nothing_waited = unsafe { CancelIoEx(HANDLE(ptr::without_provenance_mut(handle)), None) };
}
