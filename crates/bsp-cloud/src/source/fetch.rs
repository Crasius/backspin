//! The fetch lanes of one stream (`super`, module doc).
//!
//! Every lane fetches one run of blocks at a time (`blocks`, Runs) with a ranged request of
//! its own, over the target's kept connections. A lane sleeps on the stream's condition variable whenever it has nothing
//! to do, so an idle stream costs no wake-up: it wakes for a reader's wish, a moved read
//! position, a stored block, "Try again" and the close.
//!
//! # Who fetches what
//! Nothing before the stream's first read: the window starts at the read position, and a
//! lane that fetched the clip's start at the open would spend requests on a part the reader
//! may never ask for (a preview's piece, a seek on open).
//! A block a reader waits for is taken by any free lane, at once. What nobody waits for (a
//! read ahead's span, the window) is taken by at most `blocks::ahead_lanes` lanes: the count
//! that brings `AHEAD_PACE` times the clip's rate at the rate a lane measured, and never the
//! last lane, so a seek finds one free and waits for no block of the read-ahead. A seek drops
//! no request: the first build hung up the connection for it, and the new one cost more than
//! the block it saved \[untested on a bucket; a TLS connection is three round trips\].
//!
//! # The rate
//! While a game runs ([`StreamEnv::game`](super::StreamEnv)) one lane reads ahead, and every
//! fetched block moves the time at which its next block may start by the block's length over
//! the read-ahead's rate (`READ_AHEAD_FACTOR`). A block a reader waits for never waits for
//! that time. Without a game nothing is held back: the window is bounded in bytes, and the
//! lanes rest when it is full.
//!
//! # What a lane brings
//! Each fetched block's bytes over its time, the request's wait included, are averaged into
//! `Inner::lane_rate`, which sizes the read-ahead's lanes.
//!
//! # Failures
//! A request that fails in a way that may pass is tried again after a pause that doubles from
//! `StreamSetup::first_retry`; once a reader has waited through the stream's patience the
//! stream is lost. Lanes that fail in the same moment are one failure. Everything else ends
//! the stream with its reason (`remote`, What the user sees).
//!
//! # One lane asks after a failure
//! While the stream tries again, by itself after its pause or because the user said "Try
//! again" on an ended one, one lane sends one request of one block and the others wait for
//! its answer: a storage that refuses, or one that is down, is asked once a try and not once
//! a lane. The first block stored lets every lane go again.
//!
//! # Resting lanes
//! A lane that parks with nothing to do, untimed or until a time it waits for, counts as
//! resting (`Inner::resting`) until the next wake of the stream (`Shared::wake`): a stream whose
//! lanes all rest does nothing more until it is read, told to try again, closed or its clock
//! reaches a lane's time. The tests wait for that instead of a pause before they say that
//! nothing more was fetched.

use std::sync::MutexGuard;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};

use super::AHEAD_PACE;
use super::blocks::{Job, Runs, Why, ahead_lanes, next_job};
use super::remote::{Flight, Inner, Shared, StreamState, Trouble};
use crate::target::{ByteRange, ErrorClass, Problem, TargetError};

/// Runs one lane until the stream closes.
pub(super) fn run(shared: &Shared) {
    (shared.env.placement)();
    // As long as the run in flight; let go when the lane has nothing to fetch (`next`).
    let mut buffer = Vec::new();
    while let Some(job) = next(shared, &mut buffer) {
        (shared.env.placement)();
        let started = shared.env.clock.now();
        match fetch_run(shared, job, &mut buffer) {
            Ok(()) => {
                let bytes = u64::try_from(buffer.len()).unwrap_or(u64::MAX);
                shared.counts.fetched.fetch_add(bytes, Ordering::Relaxed);
                if job.why == Why::Ahead {
                    shared.counts.read_ahead.fetch_add(bytes, Ordering::Relaxed);
                }
                store(shared, job, &buffer, started);
            }
            Err(error) => failed(shared, job.index, &error),
        }
    }
}

/// How long `bytes` take at `rate` bytes per second.
fn time_for(bytes: u64, rate: u64) -> TimeSpan {
    let hns = u128::from(bytes) * u128::from(HNS_PER_SEC.unsigned_abs()) / u128::from(rate.max(1));
    TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX))
}

/// Bytes a second of `bytes` in `took`.
fn rate_of(bytes: u64, took: TimeSpan) -> u64 {
    let hns = u128::try_from(took.as_hns()).unwrap_or(0).max(1);
    let rate = u128::from(bytes) * u128::from(HNS_PER_SEC.unsigned_abs()) / hns;
    u64::try_from(rate).unwrap_or(u64::MAX)
}

/// Sleeps until the next change of the stream, or until `until` when it is given with the
/// `now` it is counted from; the lane rests meanwhile (module doc, Resting lanes).
fn rest<'a>(
    shared: &Shared,
    mut inner: MutexGuard<'a, Inner>,
    until: Option<(Timestamp, Timestamp)>,
) -> MutexGuard<'a, Inner> {
    let epoch = inner.epoch;
    inner.resting += 1;
    shared.note(&inner);
    let mut inner = match until {
        None => shared.wait(inner),
        Some((now, until)) => {
            let hns = u64::try_from(until.since(now).as_hns()).unwrap_or(0);
            shared.wait_timeout(inner, Duration::from_nanos(hns.saturating_mul(100)))
        }
    };
    // A wake set the count back to none; a wait that ended by itself takes its own back.
    if inner.epoch == epoch {
        inner.resting = inner.resting.saturating_sub(1);
    }
    inner
}

/// The next run this lane fetches; `None` once the stream is closed. A lane that finds
/// nothing to fetch lets its `buffer` go before it sleeps.
fn next(shared: &Shared, buffer: &mut Vec<u8>) -> Option<Job> {
    let lanes = shared.env.setup.lanes.max(1);
    let mut inner = shared.inner();
    loop {
        if inner.closed {
            return None;
        }
        if !inner.read_yet {
            inner = rest(shared, inner, None);
            continue;
        }
        let now = shared.env.clock.now();
        let alone = match inner.trouble {
            Trouble::Ended(_) => {
                inner = rest(shared, inner, None);
                continue;
            }
            Trouble::Retrying { until, .. } if now < until => {
                inner = rest(shared, inner, Some((now, until)));
                continue;
            }
            Trouble::Retrying { .. } | Trouble::Asking => true,
            Trouble::None => false,
        };
        if alone && !inner.flying.is_empty() {
            // Another lane asks (module doc, One lane asks after a failure).
            inner = rest(shared, inner, None);
            continue;
        }
        let game = (shared.env.game)();
        let whole = shared.env.setup.whole && !game && !inner.cramped;
        let allowed = if game {
            1
        } else if whole {
            // Everything but the lane a block a reader waits for finds free.
            lanes.saturating_sub(1).max(1)
        } else {
            ahead_lanes(shared.clip_rate, inner.lane_rate, lanes, AHEAD_PACE)
        };
        let ahead_now = inner.flying.iter().filter(|flight| flight.ahead).count();
        let flying = inner.flying_blocks();
        let wish = inner.wish(shared.ahead, whole);
        let most = if alone { 1 } else { shared.env.setup.run_blocks(game) };
        let runs = Runs { from: inner.position, most };
        let free = ahead_now < allowed;
        let Some(job) = next_job(&inner.present, &flying, &wish, (free, runs)) else {
            *buffer = Vec::new();
            inner = rest(shared, inner, None);
            continue;
        };
        if job.why == Why::Ahead && game && now < inner.ahead_free_at {
            let until = inner.ahead_free_at;
            inner = rest(shared, inner, Some((now, until)));
            continue;
        }
        let ahead = job.why == Why::Ahead;
        inner.flying.push(Flight { first: job.index, count: job.count, ahead });
        let at_once = u64::try_from(inner.flying.len()).unwrap_or(u64::MAX);
        shared.counts.most_at_once.fetch_max(at_once, Ordering::Relaxed);
        shared.note(&inner);
        return Some(job);
    }
}

/// Reads the blocks of `job` into `buffer`, which is as long as they are afterwards.
fn fetch_run(shared: &Shared, job: Job, buffer: &mut Vec<u8>) -> Result<(), TargetError> {
    let (start, _) = shared.cut.range(job.index);
    let (last, last_len) = shared.cut.range(job.index + job.count.max(1) - 1);
    let len = usize::try_from(last + last_len - start).unwrap_or(usize::MAX);
    buffer.resize(len, 0);
    let mut got = 0_usize;
    while got < len {
        let into = buffer.get_mut(got..len).unwrap_or_default();
        let range = ByteRange {
            start: start + u64::try_from(got).unwrap_or(0),
            len: u64::try_from(into.len()).unwrap_or(0),
        };
        shared.counts.requests.fetch_add(1, Ordering::Relaxed);
        shared.note(&shared.inner());
        let read = shared.target.read(&shared.remote, range, into)?;
        if read == 0 {
            let what = "the object ends before the length its copy records";
            return Err(TargetError::new(Problem::PastEnd, what));
        }
        got += read;
    }
    Ok(())
}

/// How far behind a flying block a landed one counts as early (`blocks`, In order): what the
/// lanes hold at once, each a full run.
fn reach(shared: &Shared) -> u64 {
    let lanes = u64::try_from(shared.env.setup.lanes.max(1)).unwrap_or(1);
    lanes.saturating_mul(shared.env.setup.run_blocks(false))
}

/// Puts the fetched blocks of `job` on the disk and tells the readers and the other lanes.
fn store(shared: &Shared, job: Job, bytes: &[u8], started: Timestamp) {
    let block = usize::try_from(shared.cut.block).unwrap_or(usize::MAX);
    let mut gone = Vec::new();
    let mut stored = Ok(());
    let mut landed = job.index..job.index;
    for piece in bytes.chunks(block) {
        match shared.cache.store(landed.end, piece) {
            Ok(dropped) => gone.extend(dropped),
            Err(error) => {
                stored = Err(error);
                break;
            }
        }
        landed.end += 1;
    }
    let now = shared.env.clock.now();
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let mut inner = shared.inner();
    inner.flying.retain(|flight| flight.first != job.index);
    // A quarter of the newest block: steady over a few blocks, quick after a change of line.
    let measured = rate_of(len, now.since(started));
    inner.lane_rate =
        if inner.lane_rate == 0 { measured } else { (inner.lane_rate * 3 + measured) / 4 };
    inner.ahead_free_at = inner.ahead_free_at.max(started) + time_for(len, shared.game_rate);
    for index in landed.clone() {
        inner.mark(index, true);
    }
    inner.cramped |= !gone.is_empty();
    for index in gone {
        inner.mark(index, false);
    }
    for index in landed {
        inner.settle(Some(index), reach(shared));
    }
    match stored {
        Ok(()) => {
            if matches!(inner.trouble, Trouble::Retrying { .. } | Trouble::Asking) {
                inner.trouble = Trouble::None;
                inner.detail = None;
            }
        }
        Err(error) => {
            tracing::warn!("cloud stream: a block was not written to the cache: {error}");
            inner.trouble = Trouble::Ended(StreamState::CacheFailed);
            inner.detail = Some(error.to_string());
        }
    }
    shared.wake(&mut inner);
}

/// Takes a failed fetch of the run that starts at block `index` (module doc, Failures).
fn failed(shared: &Shared, index: u64, error: &TargetError) {
    let mut inner = shared.inner();
    inner.flying.retain(|flight| flight.first != index);
    if inner.closed {
        return;
    }
    // The blocks that waited for this one in the map show now: nothing flies ahead of them.
    if inner.settle(None, reach(shared)) {
        inner.version += 1;
    }
    let now = shared.env.clock.now();
    let setup = shared.env.setup;
    let ended = match error.problem {
        Problem::Replaced => Some(StreamState::Replaced),
        Problem::Missing | Problem::PastEnd | Problem::Rejected => Some(StreamState::Gone),
        _ if error.class() == ErrorClass::Later => {
            let (since, pause, until) = match inner.trouble {
                // Another lane failed in the same moment: one failure, one pause.
                Trouble::Retrying { since, pause, until } if now < until => (since, pause, until),
                Trouble::Retrying { since, pause, .. } if inner.waiting > 0 => {
                    let pause =
                        (pause + pause).min(TimeSpan::from_hns(setup.patience.as_hns() / 2));
                    (since, pause, now + pause)
                }
                _ => (now, setup.first_retry, now + setup.first_retry),
            };
            let out_of_patience = inner.waiting > 0 && now.since(since) >= setup.patience;
            if !out_of_patience {
                inner.trouble = Trouble::Retrying { since, pause, until };
            }
            out_of_patience.then_some(StreamState::Lost)
        }
        _ => Some(StreamState::Refused),
    };
    inner.detail = Some(error.what.clone());
    if let Some(state) = ended {
        tracing::warn!("cloud stream: {state:?}: {error}");
        inner.trouble = Trouble::Ended(state);
        if state == StreamState::Replaced {
            inner.present.fill(false);
            inner.version += 1;
            drop(inner);
            // Blocks of the object that was: no later view may read them.
            shared.cache.clear();
            inner = shared.inner();
        }
    }
    shared.wake(&mut inner);
}
