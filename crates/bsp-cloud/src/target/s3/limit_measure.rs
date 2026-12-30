//! How even the user's limit holds a clip on its way up: the bytes that reach the store in every
//! tenth of a second, over real sockets with TLS (`crate::limit`).

use std::fs;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bsp_model::units::Bitrate;

use super::connection_measure::uploaded;
use super::connection_tests::{job_at, lines_held_to, server, trusting};
use super::store::{Shape, Store, Ways};
use super::*;
use crate::limit::Limits;
use crate::transfer::Lanes;
use crate::transfer::test_support::{Bench, bytes};

/// When how many bytes came.
#[derive(Clone, Default)]
struct Arrivals(Arc<Mutex<Vec<(Instant, usize)>>>);

impl Shape for Arrivals {
    fn opens(&self) {}

    #[expect(clippy::disallowed_methods, reason = "a measurement of real time")]
    fn came(&self, _connection: usize, bytes: usize) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push((Instant::now(), bytes));
    }

    fn goes(&self, _connection: usize, _bytes: usize) {}

    fn answers(&self, _connection: usize) {}
}

#[test]
#[ignore = "measure: a clip up under limits of 5, 50 and 500 Mbit/s; ten seconds"]
fn a_clip_under_the_users_limit() {
    for mbps in [5_u32, 50, 500] {
        let (server, der) = server();
        let arrivals = Arrivals::default();
        let store = Store::over(Ways::Md5, Some(server), Some(Box::new(arrivals.clone())));
        let limits = Limits::default();
        limits.up.set(Some(Bitrate::from_mbps(mbps)));
        let lines = lines_held_to(&trusting(der), LINES, &limits);
        let bench = Bench::new("limit");
        let video = bench.path("clip.mp4");
        // Three seconds of it.
        fs::write(&video, bytes(usize::try_from(mbps).unwrap() * 375_000)).unwrap();
        fs::write(video.with_extension("json"), Bench::sidecar()).unwrap();
        let target = job_at(store.endpoint(), &lines, Proof::Ahead);
        let _copy = uploaded(&target, &bench, &video, &Arc::new(Lanes::default()));
        let came = arrivals.0.lock().unwrap_or_else(PoisonError::into_inner);
        told(mbps, &came);
    }
}

fn told(mbps: u32, came: &[(Instant, usize)]) {
    let (first, last) = (came[0].0, came[came.len() - 1].0);
    let tenths = usize::try_from((last - first).as_millis() / 100).unwrap() + 1;
    let mut each = vec![0_usize; tenths];
    for (at, bytes) in came {
        each[usize::try_from((*at - first).as_millis() / 100).unwrap()] += bytes;
    }
    // The first holds the handshake, the last is not whole.
    let whole = &each[1..tenths - 1];
    let share = |bytes: usize| bytes * 100 / (usize::try_from(mbps).unwrap() * 12_500);
    let (low, high) = (whole.iter().min().unwrap(), whole.iter().max().unwrap());
    println!(
        "  {mbps} Mbit/s: {} % of it in the {} whole tenths of a second, {} % in the least of them, \
         {} % in the most",
        share(whole.iter().sum::<usize>() / whole.len()),
        whole.len(),
        share(*low),
        share(*high),
    );
}
