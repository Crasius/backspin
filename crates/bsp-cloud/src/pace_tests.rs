use std::io::Cursor;

use bsp_model::time::{ManualClock, Timestamp, WallTime};

use super::*;
use crate::wait::ClockWait;

#[test]
fn a_reader_counts_what_it_passed_on_and_fails_with_the_stop_error_after_a_stop() {
    let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(0));
    let wait = ClockWait::new(clock.clone());
    let (pace, progress) = (Pace::new(&clock, &wait), Progress::new());
    let mut reader = Watched::new(Cursor::new([1_u8; 10]), &pace, &progress);
    let mut buffer = [0_u8; 6];
    assert_eq!((reader.read(&mut buffer).unwrap(), reader.read(&mut buffer).unwrap()), (6, 4));
    assert_eq!((reader.passed(), progress.bytes().0, progress.sent()), (10, 10, 10));
    wait.stop();
    let error = reader.read(&mut buffer).unwrap_err();
    assert!(is_stopped(&error), "{error}");
    assert!(!is_stopped(&io::Error::from(io::ErrorKind::ConnectionAborted)), "only its own");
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
