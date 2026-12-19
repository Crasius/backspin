//! A TCP connection to `127.0.0.1` on a port, with a connect timeout. The host is
//! `Ipv4Addr::LOCALHOST`, never a parsed, configured or resolved address, so nothing that calls
//! this reaches past the machine: it is for a game's local API and the GSI listener's own port.
//! A game publisher's services past the machine are allowed and do not go through here.
//!
//! Two callers: the League poll client ([`crate::poll`], port 2999, a constant of its module) and
//! the GSI listener's stop, which connects to its own port once to wake its thread (module
//! `gsi::listener`).

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// Connects to `127.0.0.1:port`, waiting at most `timeout`.
pub(crate) fn connect(port: u16, timeout: Duration) -> io::Result<TcpStream> {
    TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout)
}
