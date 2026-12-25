use std::net::{IpAddr, Ipv4Addr};

use bsp_model::time::{Clock, QpcClock};
use bsp_testkit::count_allocations;

use super::*;

/// Samples of the allocation count and of the timing.
const ROUNDS: u32 = 10_000;

/// The address the ignored observation asks the route for: `BSP_LINE_TO`, or a public one.
/// Asking for a route sends nothing.
fn observed_address() -> IpAddr {
    let named = std::env::var("BSP_LINE_TO").ok().and_then(|text| text.parse().ok());
    named.unwrap_or(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)))
}

/// Microseconds per sample over [`ROUNDS`] samples, by the QPC clock around the loop: the
/// calls do not wait, so the wall time is the thread's CPU time.
fn micros_per_sample(counters: &mut LineCounters) -> f64 {
    let clock = QpcClock;
    let start = clock.now();
    for _ in 0..ROUNDS {
        counters.sample(start).expect("the interface answers");
    }
    clock.now().since(start).as_secs_f64() * 1e6 / f64::from(ROUNDS)
}

#[test]
fn a_sample_reads_the_routes_interface_and_allocates_nothing() {
    // Loopback has a route on every PC, so the test does not depend on the network.
    let mut counters = LineCounters::to(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let clock = QpcClock;
    let first = counters.sample(clock.now()).expect("the loopback interface answers");
    assert_ne!(first.interface, 0, "the row names its interface");

    let ((), allocations) = count_allocations(|| {
        for _ in 0..ROUNDS {
            counters.sample(first.at).expect("the interface answers");
        }
    });
    assert_eq!(allocations, 0, "a sample allocates nothing");

    let second = counters.sample(clock.now()).unwrap();
    assert_eq!(second.interface, first.interface);
    assert!(second.received >= first.received && second.sent >= first.sent, "counters grow");

    let v6 = LineCounters::to(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)).sample(first.at);
    assert_eq!(v6.map(|sample| sample.interface).ok(), Some(first.interface), "::1 routes too");
}

#[test]
#[ignore = "net: reads the counters of the interface that routes to the internet"]
fn observe_the_interface_that_routes_to_the_internet() {
    let mut counters = LineCounters::to(observed_address());
    let sample = counters.sample(QpcClock.now()).expect("a route to the internet");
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
    println!("observed: {:.2} us per sample", micros_per_sample(&mut counters));
}
