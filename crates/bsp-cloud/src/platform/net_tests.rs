use std::net::{IpAddr, Ipv4Addr};

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_testkit::count_allocations;

use super::*;

/// Samples of the allocation count.
const ROUNDS: u32 = 10_000;
/// When the first sample is taken; a sample only carries the moment on.
const AT: Timestamp = Timestamp::from_hns(1);

/// The address the ignored observation asks the route for: `BSP_LINE_TO`, or a public one.
/// Asking for a route sends nothing.
fn observed_address() -> IpAddr {
    let named = std::env::var("BSP_LINE_TO").ok().and_then(|text| text.parse().ok());
    named.unwrap_or(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)))
}

#[test]
fn a_sample_reads_the_routes_interface_and_allocates_nothing() {
    // Loopback has a route on every PC, so the test does not depend on the network.
    let mut counters = LineCounters::to(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let first = counters.sample(AT).expect("the loopback interface answers");
    assert_ne!(first.interface, 0, "the row names its interface");

    let ((), allocations) = count_allocations(|| {
        for _ in 0..ROUNDS {
            counters.sample(first.at).expect("the interface answers");
        }
    });
    assert_eq!(allocations, 0, "a sample allocates nothing");

    let second = counters.sample(AT + TimeSpan::from_secs(1)).unwrap();
    assert_eq!(second.interface, first.interface);
    assert!(second.received >= first.received && second.sent >= first.sent, "counters grow");

    let v6 = LineCounters::to(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)).sample(first.at);
    assert_eq!(v6.map(|sample| sample.interface).ok(), Some(first.interface), "::1 routes too");
}

#[test]
#[ignore = "net: reads the counters of the interface that routes to the internet"]
fn observe_the_interface_that_routes_to_the_internet() {
    let mut counters = LineCounters::to(observed_address());
    let sample = counters.sample(AT).expect("a route to the internet");
    let row = &counters.row;
    let alias: Vec<u16> = row.Alias.iter().copied().take_while(|&unit| unit != 0).collect();
    println!(
        "observed: alias {:?}, type {}, link {} / {} bit/s (send / receive), luid {:#x}, \
         received {} B, sent {} B",
        String::from_utf16_lossy(&alias),
        row.Type,
        row.TransmitLinkSpeed,
        row.ReceiveLinkSpeed,
        sample.interface,
        sample.received,
        sample.sent,
    );
    assert!(sample.received > 0 && sample.sent > 0, "an interface in use has counted bytes");
}
