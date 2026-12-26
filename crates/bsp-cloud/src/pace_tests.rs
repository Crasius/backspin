use std::io::Cursor;

use bsp_model::time::{ManualClock, WallTime};

use super::*;
use crate::wait::ClockWait;

const START: Timestamp = Timestamp::from_hns(1);

fn clock() -> ManualClock {
    ManualClock::new(START, WallTime::from_unix_millis(0))
}

/// Takes `want` bytes at a time for `span` of the clock; the bytes granted and the waits.
fn drain(bucket: &mut TokenBucket, want: u64, span: TimeSpan) -> (u64, u32) {
    let mut now = START;
    let end = now + span;
    let (mut granted, mut waits) = (0, 0);
    while now < end {
        match bucket.take(want, now) {
            Ok(bytes) => granted += bytes,
            Err(pause) => {
                now = now + pause;
                waits += 1;
            }
        }
    }
    (granted, waits)
}

#[test]
fn the_bucket_grants_the_rate_over_30_s_with_about_20_wake_ups_a_second() {
    for (rate, mbps) in [(125_000_u64, 1), (1_250_000, 10), (12_500_000, 100)] {
        let mut bucket = TokenBucket::new(Bitrate::from_mbps(mbps), START);
        assert_eq!(bucket.rate(), rate);
        let (granted, waits) = drain(&mut bucket, 64 * 1024, TimeSpan::from_secs(30));
        let exact = rate * 30;
        // The last wait may end past the span by one quantum.
        let quantum = (rate / 20).max(4096);
        assert!(granted.abs_diff(exact) <= quantum, "{mbps} Mbit/s: {granted} of {exact}");
        // A read that does not divide the quantum leaves a rest, so a wait fills a little
        // less than a twentieth of a second now and then.
        assert!((30 * 19..=30 * 22).contains(&waits), "{mbps} Mbit/s: {waits} waits in 30 s");
    }
}

#[test]
fn a_rate_that_does_not_divide_a_tick_does_not_drift() {
    // 999,999 bit/s is 124,999 bytes a second: no whole number of bytes per 100 ns.
    let mut bucket = TokenBucket::new(Bitrate::from_bps(999_999), START);
    let (granted, _) = drain(&mut bucket, 1000, TimeSpan::from_secs(600));
    let exact = 124_999_u64 * 600;
    assert!(granted.abs_diff(exact) <= 124_999 / 20, "{granted} of {exact}");
}

#[test]
fn a_pause_fills_the_bucket_to_a_tenth_of_a_second_and_no_further() {
    let mut bucket = TokenBucket::new(Bitrate::from_mbps(8), START);
    assert_eq!(bucket.take(1 << 30, START), Err(TimeSpan::from_millis(50)), "empty at first");
    let after_an_hour = START + TimeSpan::from_secs(3600);
    assert_eq!(bucket.take(1 << 30, after_an_hour), Ok(100_000), "the burst, not an hour's bytes");
    bucket.give_back(60_000);
    assert_eq!(bucket.take(1 << 30, after_an_hour), Ok(60_000), "what was given back");
    // A small wish waits for a twentieth of a second of the rate, and then is served.
    assert_eq!(bucket.take(1000, after_an_hour), Err(TimeSpan::from_millis(50)));
    assert_eq!(bucket.take(1000, after_an_hour + TimeSpan::from_millis(1)), Ok(1000));
    // A clock that steps back fills nothing and does not panic.
    assert!(bucket.take(1000, START).is_err());
}

#[test]
fn a_low_rate_still_moves_whole_packets() {
    let mut bucket = TokenBucket::new(Bitrate::from_kbps(64), START);
    let wait = bucket.take(1 << 20, START).unwrap_err();
    assert_eq!(wait, TimeSpan::from_millis(512), "4 KiB at 8000 bytes a second");
    assert_eq!(bucket.take(1 << 20, START + wait), Ok(4096));
}

#[test]
fn a_paced_reader_takes_the_time_the_rate_asks_and_counts_what_it_passed_on() {
    let clock = clock();
    let wait = ClockWait::new(clock.clone());
    let pace = Pace::new(&clock, &wait, Some(Bitrate::from_mbps(8)));
    assert_eq!(pace.rate(), Some(1_000_000));
    let progress = Progress::new();
    let bytes = vec![7_u8; 3_000_000];
    let mut read = Vec::new();
    Paced::new(Cursor::new(&bytes), &pace, &progress).read_to_end(&mut read).unwrap();
    assert!(read == bytes, "the bytes pass unchanged");
    assert_eq!(progress.bytes().0, 3_000_000);
    let took = clock.now().since(START);
    assert!(took >= TimeSpan::from_millis(2950) && took <= TimeSpan::from_millis(3050), "{took}");
    let longest = wait.waits().into_iter().fold(TimeSpan::ZERO, TimeSpan::max);
    assert!(longest <= TimeSpan::from_millis(50), "one quantum at most: {longest}");
}

#[test]
fn a_reader_gives_back_what_its_source_did_not_fill() {
    let clock = clock();
    let wait = ClockWait::new(clock.clone());
    let pace = Pace::new(&clock, &wait, Some(Bitrate::from_mbps(8)));
    let progress = Progress::new();
    clock.advance(TimeSpan::from_secs(1));
    // The bucket holds 100,000 bytes; the source has 10.
    let mut reader = Paced::new(Cursor::new([1_u8; 10]), &pace, &progress);
    let mut buffer = vec![0_u8; 50_000];
    assert_eq!(reader.read(&mut buffer).unwrap(), 10);
    assert_eq!(pace.take(1 << 20).unwrap(), 99_990, "49,990 unused bytes went back");
    assert_eq!(wait.waits(), [], "no wait: the bucket was full");
}

#[test]
fn a_stop_fails_the_read_with_the_stop_error_with_or_without_a_rate() {
    let clock = clock();
    for rate in [None, Some(Bitrate::from_mbps(8))] {
        let wait = ClockWait::new(clock.clone());
        let pace = Pace::new(&clock, &wait, rate);
        let progress = Progress::new();
        let mut reader = Paced::new(Cursor::new(vec![0_u8; 100_000]), &pace, &progress);
        let mut buffer = [0_u8; 1000];
        assert_eq!(reader.read(&mut buffer).unwrap(), 1000);
        wait.stop();
        let error = reader.read(&mut buffer).unwrap_err();
        assert!(is_stopped(&error), "{error}");
    }
    assert!(!is_stopped(&io::Error::from(io::ErrorKind::ConnectionAborted)), "only its own");
    let unused = ClockWait::new(clock.clone());
    let free = Pace::free(&clock, &unused);
    assert_eq!((free.rate(), free.take(u64::MAX).unwrap()), (None, u64::MAX));
}

#[test]
fn progress_takes_back_a_failed_piece() {
    let progress = Progress::new();
    progress.begin(100, 1000);
    progress.add(50);
    progress.take_back(30);
    assert_eq!(progress.bytes(), (120, 1000));
    progress.take_back(500);
    assert_eq!(progress.bytes(), (0, 1000), "never below zero");
    assert_eq!(progress.sent(), 50, "what left this PC stays counted");
    progress.begin(0, 10);
    progress.add(7);
    assert_eq!(progress.sent(), 57, "and goes on over the next file");
}

/// The user's rate is one limit on every connection (module doc, One budget): two readers
/// that share a budget pass the rate between them, not the rate each.
#[test]
fn readers_that_share_a_budget_pass_the_rate_together() {
    let clock = clock();
    let wait = ClockWait::new(clock.clone());
    let passed = |shared: bool| {
        let start = bsp_model::time::Clock::now(&clock);
        let budget = Budget::new(Some(Bitrate::from_mbps(1)), start);
        let own = Pace::new(&clock, &wait, Some(Bitrate::from_mbps(1)));
        let paces = if shared {
            [Pace::sharing(&clock, &wait, &budget), Pace::sharing(&clock, &wait, &budget)]
        } else {
            [Pace::sharing(&clock, &wait, &budget), own]
        };
        let progress = Progress::new();
        let mut readers = paces.each_ref().map(|pace| Paced::new(io::repeat(7), pace, &progress));
        let mut buffer = vec![0_u8; 16 * 1024];
        let end = start + TimeSpan::from_secs(30);
        while bsp_model::time::Clock::now(&clock) < end {
            for reader in &mut readers {
                let _count = reader.read(&mut buffer).unwrap();
            }
        }
        assert_eq!(readers.each_ref().map(Paced::passed).iter().sum::<u64>(), progress.sent());
        progress.sent()
    };
    let rate = 125_000_u64;
    let together = passed(true);
    // The burst at the start and the last quantum past the end.
    assert!(together.abs_diff(rate * 30) <= rate / 5, "{together} of {}", rate * 30);
    let apart = passed(false);
    assert!(apart > rate * 30 * 3 / 2, "two budgets pass about twice as much: {apart}");
}

#[test]
fn a_progress_tells_every_change() {
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let hears = std::sync::Arc::clone(&told);
    let progress =
        Progress::telling(Box::new(move |done, total| hears.lock().unwrap().push((done, total))));
    progress.begin(0, 10);
    progress.add(6);
    progress.take_back(2);
    assert_eq!(*told.lock().unwrap(), [(0, 10), (6, 10), (4, 10)]);
}
