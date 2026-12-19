use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use bsp_model::time::{Clock, QpcClock};
use bsp_testkit::count_allocations;

use super::*;

/// Samples of the allocation count and of the timing.
const ROUNDS: u32 = 10_000;

/// The address the ignored observations ask the route for: `BSP_LINE_TO`, or a public one.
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
    println!("loopback: {:.2} us per sample", micros_per_sample(&mut counters));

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

/// Records a counter series for the fixtures in `tests/fixtures/line_series/`: one line per
/// second with the milliseconds since the start, the wall clock in milliseconds (to lay an
/// upload's own log beside it) and the two counters, into `BSP_LINE_OUT`,
/// for `BSP_LINE_SECONDS` seconds (60 without it).
#[test]
#[ignore = "net: records the interface's counters for a minute into a file"]
#[expect(
    clippy::disallowed_methods,
    reason = "the recording test owns its thread and sleeps a second between two samples"
)]
fn record_a_counter_series() {
    let out = std::env::var_os("BSP_LINE_OUT").expect("BSP_LINE_OUT names the file to write");
    let seconds = std::env::var("BSP_LINE_SECONDS").ok().and_then(|text| text.parse().ok());
    let seconds: u32 = seconds.unwrap_or(60);
    let clock = QpcClock;
    let mut counters = LineCounters::to(observed_address());
    let start = clock.now();
    let mut series = String::new();
    for _ in 0..=seconds {
        let sample = counters.sample(clock.now()).expect("a route to the internet");
        let (ms, wall) = (sample.at.since(start).as_millis(), clock.wall_now().as_unix_millis());
        writeln!(series, "{ms} {wall} {} {}", sample.received, sample.sent).unwrap();
        std::thread::sleep(Duration::from_secs(1));
    }
    std::fs::write(out, series).unwrap();
}
