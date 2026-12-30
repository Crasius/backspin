//! The user's limit on a clock the tests step: what may go when, a change and a stop.

use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

use super::*;
use crate::wait::StepClock;

fn never() -> bool {
    false
}

/// A limit of `kbps` kilobytes a second whose credit is used up, and its clock.
fn at_work(kbps: u32) -> (StepClock, Limits) {
    let clock = StepClock::new();
    let limits = Limits::on(&(Arc::new(clock.clone()) as Arc<dyn Clock>), &clock.timing());
    limits.up.set(Some(Bitrate::from_kbps(kbps * 8)));
    let credit =
        usize::try_from(BEHIND.as_hns() / 10_000).unwrap() * usize::try_from(kbps).unwrap();
    assert!(limits.up.pay(credit, &never));
    (clock, limits)
}

#[test]
fn without_a_limit_everything_goes_at_once() {
    let limits = Limits::default();
    assert_eq!(limits.up.at_once(), usize::MAX);
    assert!(limits.up.pay(usize::MAX, &never) && limits.down.pay(usize::MAX, &never));
}

#[test]
fn payers_go_one_after_another_at_the_rate_however_many_they_are() {
    let (clock, limits) = at_work(1000);
    assert_eq!(limits.up.at_once(), 10_000, "a hundredth of a second of it");
    let (went, order) = mpsc::channel();
    std::thread::scope(|scope| {
        // Three seconds of the rate, from three connections: one goes with each second.
        for _ in 0..3 {
            let (limits, clock, went) = (&limits, &clock, went.clone());
            scope.spawn(move || {
                assert!(limits.up.pay(1_000_000, &never));
                went.send(clock.now()).unwrap();
            });
        }
        let start = clock.now();
        let mut at = Vec::new();
        for _ in 0..3 {
            at.push(order.recv().unwrap().since(start));
            clock.advance(TimeSpan::from_secs(1));
        }
        assert_eq!(at, [0, 1, 2].map(TimeSpan::from_secs));
    });
}

/// Regression: another limit stopped every job, and their parts on the way went again.
#[test]
fn a_change_holds_at_once_for_who_waits_already() {
    let (_clock, limits) = at_work(1);
    assert!(limits.up.pay(1_000_000, &never));
    std::thread::scope(|scope| {
        // Both would wait for a quarter of an hour, on a clock that stands still.
        let waiting = [0, 1].map(|_| scope.spawn(|| limits.up.pay(1_000, &never)));
        limits.up.set(None);
        for own in waiting {
            assert!(own.join().unwrap());
        }
    });
}

#[test]
fn a_stop_ends_the_wait_and_the_other_direction_has_its_own() {
    let (_clock, limits) = at_work(1);
    assert!(limits.up.pay(1_000_000, &never));
    assert!(limits.down.pay(1_000_000, &never) && limits.down.pay(1_000_000, &never));
    let stopped = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| limits.up.pay(1, &|| stopped.load(Ordering::SeqCst)));
        stopped.store(true, Ordering::SeqCst);
        limits.wake();
        assert!(!waiting.join().unwrap());
    });
}

#[test]
fn the_lowest_rate_of_all_places_holds_for_every_upload() {
    let limits = Limits::default();
    let at_once = |mbps: u32| usize::try_from(mbps * 1_000_000 / 8 / 100).unwrap();
    limits.holds_uploads("a", Some(Bitrate::from_mbps(50)));
    limits.holds_uploads("b", Some(Bitrate::from_mbps(20)));
    assert_eq!(limits.up.at_once(), at_once(20));
    limits.holds_uploads("b", None);
    assert_eq!(limits.up.at_once(), at_once(50));
    limits.holds_uploads("a", None);
    assert_eq!((limits.up.at_once(), limits.down.at_once()), (usize::MAX, usize::MAX));
}
