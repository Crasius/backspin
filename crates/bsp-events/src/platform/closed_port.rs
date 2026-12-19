//! A loopback TCP port held bound and not listening, for the tests of the poll client: Windows
//! socket calls, which live in this platform module (RS-DONT-03).
#![expect(
    unsafe_code,
    reason = "socket calls for a port held bound and not listening; each block is one call"
)]

use std::mem;
use std::net::Ipv4Addr;

use windows_sys::Win32::Networking::WinSock::{
    AF_INET, INVALID_SOCKET, IPPROTO_TCP, SOCK_STREAM, SOCKADDR, SOCKADDR_IN, SOCKET, WSADATA,
    WSAStartup, bind, closesocket, getsockname, socket,
};

/// A loopback TCP port held bound and not listening until the value drops (the poll client's
/// tests, A port nobody listens on): a connect to it is refused, and no other socket takes it
/// meanwhile.
pub(crate) struct ClosedPort {
    socket: SOCKET,
    pub(crate) port: u16,
}

impl ClosedPort {
    pub(crate) fn new() -> Self {
        // SAFETY: an all-zero WSADATA is a valid value for WinSock to fill.
        let mut data: WSADATA = unsafe { mem::zeroed() };
        // SAFETY: `data` is a writable WSADATA; WinSock counts the start, so std's own stays.
        let started = unsafe { WSAStartup(0x0202, &raw mut data) };
        assert_eq!(started, 0, "WinSock started");
        // SAFETY: plain arguments; a failure is INVALID_SOCKET.
        let socket = unsafe { socket(i32::from(AF_INET), SOCK_STREAM, IPPROTO_TCP) };
        assert_ne!(socket, INVALID_SOCKET, "a socket: {}", std::io::Error::last_os_error());
        // SAFETY: an all-zero SOCKADDR_IN is a valid value; the fields set below make it
        // 127.0.0.1 with port 0, which asks for any free port.
        let mut address: SOCKADDR_IN = unsafe { mem::zeroed() };
        address.sin_family = AF_INET;
        address.sin_addr.S_un.S_addr = u32::from(Ipv4Addr::LOCALHOST).to_be();
        let size = i32::try_from(mem::size_of::<SOCKADDR_IN>()).unwrap();
        // SAFETY: `address` is a SOCKADDR_IN of `size` bytes, alive for the call.
        let bound = unsafe { bind(socket, (&raw const address).cast::<SOCKADDR>(), size) };
        assert_eq!(bound, 0, "bound: {}", std::io::Error::last_os_error());
        let mut length = size;
        // SAFETY: `address` and `length` are writable and `length` holds its size.
        let named =
            unsafe { getsockname(socket, (&raw mut address).cast::<SOCKADDR>(), &raw mut length) };
        assert_eq!(named, 0, "its name: {}", std::io::Error::last_os_error());
        Self { socket, port: u16::from_be(address.sin_port) }
    }
}

impl Drop for ClosedPort {
    fn drop(&mut self) {
        // SAFETY: the socket is this value's own and closed only here.
        unsafe { closesocket(self.socket) };
    }
}
