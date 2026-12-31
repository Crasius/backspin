//! A name's addresses of one family, from Windows' resolver ([`look_up`]). The standard library asks
//! only for both families at once (`crate::http::names`, Two questions side by side).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::sync::OnceLock;

use windows::Win32::Networking::WinSock::{
    ADDRINFOW, AF_INET, AF_INET6, FreeAddrInfoW, GetAddrInfoW, SOCK_STREAM, SOCKADDR_IN,
    SOCKADDR_IN6, WSADATA, WSAStartup,
};
use windows::core::{HSTRING, PCWSTR};

use crate::http::names::Family;

/// The version of Winsock that is asked for, 2.2.
const WINSOCK: u16 = 0x0202;

/// The list Windows allocated, given back with the value.
struct Answer(*mut ADDRINFOW);

impl Drop for Answer {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the list came from `GetAddrInfoW` and is freed once, here.
            unsafe { FreeAddrInfoW(Some(self.0)) };
        }
    }
}

/// Whether Winsock is there. It is started once and stays for the program's life.
fn is_started() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        let mut data = WSADATA::default();
        // SAFETY: the call fills the valid local `data`.
        unsafe { WSAStartup(WINSOCK, &raw mut data) == 0 }
    })
}

/// The addresses of `host` in `family`, in the system's order; none when it has none or the
/// resolver failed. It takes as long as Windows does.
pub(crate) fn look_up(host: &str, family: Family) -> Vec<IpAddr> {
    if host.contains('\0') || !is_started() {
        return Vec::new();
    }
    let family = match family {
        Family::V4 => AF_INET,
        Family::V6 => AF_INET6,
    };
    let hints = ADDRINFOW {
        ai_family: i32::from(family.0),
        ai_socktype: SOCK_STREAM.0,
        ..ADDRINFOW::default()
    };
    let mut answer = Answer(ptr::null_mut());
    let name = HSTRING::from(host);
    // SAFETY: the name is a string with its end and the hints are whole, both alive for the call, which
    // writes one pointer to the valid `answer`.
    let failed =
        unsafe { GetAddrInfoW(&name, PCWSTR::null(), Some(&raw const hints), &raw mut answer.0) };
    if failed != 0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut next = answer.0.cast_const();
    // SAFETY: `next` is null or an entry of the list, which lives as long as `answer`.
    while let Some(entry) = unsafe { next.as_ref() } {
        found.extend(address_of(entry));
        next = entry.ai_next.cast_const();
    }
    found
}

fn address_of(entry: &ADDRINFOW) -> Option<IpAddr> {
    let (at, length) = (entry.ai_addr.cast_const(), entry.ai_addrlen);
    if at.is_null() {
        return None;
    }
    if entry.ai_family == i32::from(AF_INET.0) && length >= size_of::<SOCKADDR_IN>() {
        // SAFETY: the entry's family and length say that a whole SOCKADDR_IN lies there.
        let own = unsafe { at.cast::<SOCKADDR_IN>().read_unaligned() };
        // SAFETY: the union is 32 bits of plain data, so every view of it is defined.
        let bits = unsafe { own.sin_addr.S_un.S_addr };
        return Some(Ipv4Addr::from(bits.to_ne_bytes()).into());
    }
    if entry.ai_family == i32::from(AF_INET6.0) && length >= size_of::<SOCKADDR_IN6>() {
        // SAFETY: the entry's family and length say that a whole SOCKADDR_IN6 lies there.
        let own = unsafe { at.cast::<SOCKADDR_IN6>().read_unaligned() };
        // SAFETY: the union is 16 bytes of plain data, so every view of it is defined.
        let bytes = unsafe { own.sin6_addr.u.Byte };
        return Some(Ipv6Addr::from(bytes).into());
    }
    None
}
