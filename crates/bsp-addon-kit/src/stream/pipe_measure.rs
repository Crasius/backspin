//! What the data pipe carries (run by hand, RS-TEST-06).

use std::time::Duration;

use bsp_addon::block::ANSWER_HEAD;
use bsp_model::time::{Clock as _, QpcClock, Timestamp};

use super::tests::{addon, ask, bytes, connect, nowhere, track};
use super::*;

/// Real time since `at`, from the QPC clock (RS-ENG-01).
fn since(at: Timestamp) -> Duration {
    let hns = u64::try_from(QpcClock.now().since(at).as_hns()).unwrap();
    Duration::from_nanos(hns * 100)
}

/// The kit's server: the data pipe's throughput and a 2 MiB block's round trip (a measurement
/// before the kit: 4,139 to 4,738 MiB/s, p99 0.60 to 0.67 ms).
#[test]
#[ignore = "measure: the data pipe's throughput and round trip; a quiet machine and --nocapture"]
fn the_data_pipes_throughput_and_a_blocks_round_trip() {
    let served = serve(&addon(), 3, vec![track(bytes(BLOCK_LEN * 64), None)], &nowhere()).unwrap();
    let now = connect(&served.tracks()[0].pipes[0]);
    let mut buffer = vec![0; ANSWER_HEAD + BLOCK_LEN];
    let mut trips = Vec::new();
    let started = QpcClock.now();
    for round in 0..1000_u64 {
        let at = QpcClock.now();
        let request = BlockRequest { stream: 3, track: 0, block: round % 64 };
        assert_eq!(ask(&now, request, &mut buffer).status, BlockStatus::Ok);
        trips.push(since(at));
    }
    let total = since(started);
    trips.sort();
    let mib = 1000.0 * 2.0 / total.as_secs_f64();
    let (p50, p99, max) = (trips[500], trips[990], trips[999]);
    println!("observed: {mib:.0} MiB/s; round trip p50 {p50:?}, p99 {p99:?}, max {max:?}");
    drop(now);
    served.close();
}
