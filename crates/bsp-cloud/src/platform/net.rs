//! The byte counters of the network interface that routes to the target
//! (`docs/architecture.md`, Cloud, The gates, Quiet line).
//!
//! [`LineCounters`] is made for one address, the target endpoint's, which the caller resolved.
//! Each [`LineCounters::sample`] asks Windows which interface routes there now
//! (`GetBestInterfaceEx`) and reads that interface's row (`GetIfEntry2`): `InOctets` and
//! `OutOctets`, 64-bit counts since the interface came up \[docs: `MIB_IF_ROW2`\]. The route is
//! asked every time, so a move from Wi-Fi to the cable shows as another interface in the next
//! sample, and the quiet-line rule starts over (`crate::gate::line`).
//!
//! The row is 1352 bytes and lives in the sampler, so a sample allocates nothing here (a test
//! counts). `GetIfTable2` would return every interface in a table the system allocates and
//! the caller frees, per call; one row is all the rule needs.
//!
//! The calls only read this PC's own interface table. Nothing is sent, and nothing here
//! opens a socket.

use std::io;
use std::net::IpAddr;

use windows::Win32::NetworkManagement::IpHelper::{GetBestInterfaceEx, GetIfEntry2, MIB_IF_ROW2};
use windows::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, IN_ADDR, IN_ADDR_0, IN6_ADDR, IN6_ADDR_0, SOCKADDR, SOCKADDR_IN,
    SOCKADDR_IN6,
};

use bsp_model::time::Timestamp;

use crate::gate::line::Sample;

/// The address a route is asked for, in the shape Windows takes.
enum Destination {
    V4(SOCKADDR_IN),
    V6(SOCKADDR_IN6),
}

impl Destination {
    fn of(address: IpAddr) -> Self {
        match address {
            IpAddr::V4(v4) => Self::V4(SOCKADDR_IN {
                sin_family: AF_INET,
                // The octets are in network order already, as `S_addr` holds them.
                sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(v4.octets()) } },
                ..SOCKADDR_IN::default()
            }),
            IpAddr::V6(v6) => Self::V6(SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_addr: IN6_ADDR { u: IN6_ADDR_0 { Byte: v6.octets() } },
                ..SOCKADDR_IN6::default()
            }),
        }
    }

    fn as_ptr(&self) -> *const SOCKADDR {
        match self {
            Self::V4(v4) => std::ptr::from_ref(v4).cast(),
            Self::V6(v6) => std::ptr::from_ref(v6).cast(),
        }
    }
}

/// The interface that routes to `to` now.
fn interface_to(to: &Destination) -> io::Result<u32> {
    let mut index = 0_u32;
    // SAFETY: `to` holds a whole SOCKADDR_IN or SOCKADDR_IN6 whose family says which, alive for the
    // call; the call writes one u32 to the valid local `index`.
    let routed = unsafe { GetBestInterfaceEx(to.as_ptr(), &raw mut index) };
    if routed == 0 { Ok(index) } else { Err(io::Error::from_raw_os_error(routed.cast_signed())) }
}

/// Whether this PC has a way to `address`; whether anybody answers there is not asked.
pub(crate) fn has_route(address: IpAddr) -> bool {
    interface_to(&Destination::of(address)).is_ok()
}

/// The counters of the interface that routes to one address (module doc).
pub struct LineCounters {
    to: Destination,
    row: Box<MIB_IF_ROW2>,
}

impl LineCounters {
    /// The sampler for the route to `address`.
    pub fn to(address: IpAddr) -> Self {
        Self { to: Destination::of(address), row: Box::default() }
    }

    /// Reads the counters of the interface that routes to the address now, stamped `at`.
    pub fn sample(&mut self, at: Timestamp) -> io::Result<Sample> {
        let index = interface_to(&self.to)?;
        // The LUID wins over the index when it is set \[docs: `GetIfEntry2`\], and the row
        // still holds the one of the sample before.
        self.row.InterfaceLuid = NET_LUID_LH { Value: 0 };
        self.row.InterfaceIndex = index;
        // SAFETY: the row is a valid, exclusively borrowed MIB_IF_ROW2 with its index set; the
        // call fills the rest of it.
        let read = unsafe { GetIfEntry2(&raw mut *self.row) };
        if read.is_err() {
            return Err(io::Error::from_raw_os_error(read.0.cast_signed()));
        }
        // SAFETY: both fields of the union are 64 bits of plain data, so reading `Value` is
        // defined whatever the call wrote.
        let interface = unsafe { self.row.InterfaceLuid.Value };
        Ok(Sample { at, interface, received: self.row.InOctets, sent: self.row.OutOctets })
    }
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;
