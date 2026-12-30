//! The fetch lanes of one stream (`super`, module doc).
//!
//! Every lane fetches one run of blocks at a time (`blocks`, Runs) with a ranged request of
//! its own, over the target's kept connections. A lane sleeps on the stream's condition variable
//! whenever it has nothing to do, so an idle stream costs no wake-up: it wakes for a reader's wish,
//! a moved read position and the close.
//!
//! # Who fetches what
//! Nothing before the stream's first read: the window starts at the read position, and a
//! lane that fetched the clip's start at the open would spend requests on a part the reader
//! may never ask for (a preview's piece, a seek on open).
//! A block a reader waits for is taken by any free lane, at once. What nobody waits for is taken by
//! three lanes of four at most (`blocks`, Lanes for the read-ahead), so a seek finds some free and
//! waits for no block of the read-ahead. A seek drops no request: the first build hung up the
//! connection for it, and the new one cost more than the block it saved \[untested on a bucket; a TLS
//! connection is three round trips\].
//!
//! # From the line to the file
//! The bytes of a run come into the lane's buffer, which holds one block, and each block goes to its
//! file once it is whole: a reader has the first of a run while the rest is still on the line, and a
//! connection that breaks costs the block it was at ([`Landing`]).
//!
//! A lane takes no bytes while what plays next is on its way on another (`stream`, What plays next
//! comes first). Its request stays; one that breaks meanwhile, because the target does not wait that
//! long, is no failure: a lane asks for the rest again.
//!
//! # What a lane brings
//! Each run's bytes over its time, the request's wait included, are averaged into
//! `Inner::lane_rate`, which sizes the read-ahead's lanes.
//!
//! # Failures
//! A request that fails in a way that may pass is tried again after a pause that doubles from
//! `StreamSetup::first_retry`; once a reader has waited through the stream's patience the
//! stream is lost. Lanes that fail in the same moment are one failure. Everything else ends
//! the stream with its reason (`stream`, The end).
//!
//! # One lane asks after a failure
//! While the stream tries again after its pause, one lane sends one request of one block and the
//! others wait for its answer: a storage that is down is asked once a try and not once a lane. The
//! first block stored lets every lane go again.
//!
//! # Resting lanes
//! A lane that parks with nothing to do, untimed or until a time it waits for, counts as
//! resting (`Inner::resting`) until the next wake of the stream (`Shared::wake`): a stream whose
//! lanes all rest does nothing more until it is read, closed or its clock reaches a lane's time. The
//! time follows the stream's `Timing`: on a clock a test steps, every step is a wake of the stream.
//! The tests wait for the rest instead of a pause before they say that nothing more was fetched.

use std::fs::File;
use std::io;
use std::os::windows::fs::FileExt as _;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard};

use bsp_i18n::text;
use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};

use super::AHEAD_PACE;
use super::blocks::{Flight, Job, Runs, Why, ahead_lanes, most_ahead, next_job};
use super::stream::{Ended, Inner, Shared, Trouble};
use crate::target::{ByteRange, ErrorClass, Problem, Sink, TargetError};

/// Runs lane `lane` until the stream closes.
pub(super) fn run(shared: &Shared, lane: usize) {
    (shared.env.placement)();
    // One block; let go when the lane has nothing to fetch (`next`).
    let mut buffer = Vec::new();
    while let Some(job) = next(shared, lane, &mut buffer) {
        (shared.env.placement)();
        let started = shared.env.clock.now();
        let mut landing = Landing::new(shared, (lane, job), &mut buffer);
        let fetched = landing.fill();
        let (failed, gave_way) = (landing.failed.take(), landing.gave_way);
        let mut inner = shared.inner();
        inner.flying.retain(|flight| flight.lane != lane);
        inner.settle(None, reach(shared));
        match (fetched, failed) {
            (Ok(_), _) if gave_way => {}
            (Ok(bytes), _) => {
                // A quarter of the newest run: steady over a few runs, quick after a change of line.
                let measured = rate_of(bytes, shared.env.clock.now().since(started));
                let before = inner.lane_rate;
                inner.lane_rate = if before == 0 { measured } else { (before * 3 + measured) / 4 };
            }
            (Err(_), Some(error)) => {
                tracing::warn!("cloud stream: a block was not written to the cache: {error}");
                inner.detail = Some(error.to_string().into());
                inner.trouble = Trouble::Ended(Ended::CacheFailed);
            }
            (Err(error), None) if gave_way && error.class() == ErrorClass::Later => {
                tracing::debug!("cloud stream: a request that gave way broke: {error}");
            }
            (Err(error), None) => failed_at_the_target(shared, &mut inner, &error),
        }
        shared.wake(&mut inner);
    }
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
        Some((now, until)) => shared.wait_for_time(inner, until.since(now)),
    };
    // A wake set the count back to none; a wait that ended by itself takes its own back.
    if inner.epoch == epoch {
        inner.resting = inner.resting.saturating_sub(1);
    }
    inner
}

/// The next run lane `lane` fetches; `None` once the stream is closed. A lane that finds
/// nothing to fetch lets its `buffer` go before it sleeps.
fn next(shared: &Shared, lane: usize, buffer: &mut Vec<u8>) -> Option<Job> {
    let lanes = shared.env.setup.lanes.max(1);
    let mut inner = shared.inner();
    loop {
        if inner.closed {
            return None;
        }
        let now = shared.env.clock.now();
        let alone = match inner.trouble {
            Trouble::Retrying { until, .. } if now < until => {
                inner = rest(shared, inner, Some((now, until)));
                continue;
            }
            Trouble::Retrying { .. } => true,
            Trouble::None => false,
            Trouble::Ended(_) => {
                *buffer = Vec::new();
                inner = rest(shared, inner, None);
                continue;
            }
        };
        // Another lane asks (module doc, One lane asks after a failure), or nobody reads yet.
        if !inner.is_read() || (alone && !inner.flying.is_empty()) {
            inner = rest(shared, inner, None);
            continue;
        }
        let whole = shared.env.setup.whole && !inner.cramped;
        let allowed = if whole {
            most_ahead(lanes)
        } else {
            ahead_lanes(shared.clip_rate, inner.lane_rate, lanes, AHEAD_PACE)
        };
        // One lane at least stays for a reader that waits.
        let (reading, ahead) = inner.reading_ahead();
        let most = if alone { 1 } else { shared.env.setup.run_blocks() };
        let runs = Runs { from: inner.position(), most };
        let wish = inner.wish(shared.ahead, whole);
        let free = reading < allowed && ahead + 1 < lanes.max(2);
        let job = next_job(&inner.present, &inner.flying, &wish, (free, runs));
        let flight = |job: Job| {
            let (next, end) = (job.index, job.index + job.count);
            (job, Flight { lane, next, end, why: job.why })
        };
        // What gives way is not asked for before it may go.
        let job = job.map(flight).filter(|(_, flight)| !inner.gives_way(flight));
        let Some((job, flight)) = job else {
            *buffer = Vec::new();
            inner = rest(shared, inner, None);
            continue;
        };
        inner.flying.push(flight);
        let at_once = u64::try_from(inner.flying.len()).unwrap_or(u64::MAX);
        shared.counts.most_at_once.fetch_max(at_once, Ordering::Relaxed);
        shared.note(&inner);
        return Some(job);
    }
}

/// The blocks of a run on their way into their files (module doc, From the line to the file).
struct Landing<'a> {
    shared: &'a Shared,
    lane: usize,
    job: Job,
    /// The block the buffer is for, and how many bytes of it are there.
    block: u64,
    filled: usize,
    buffer: &'a mut Vec<u8>,
    /// The file of the stretch the run is in, and its number.
    file: Option<(u64, u32, Arc<File>)>,
    /// Why a block did not get into its file.
    failed: Option<io::Error>,
    /// It took no bytes for a while ([`Landing::give_way`]).
    gave_way: bool,
}

impl<'a> Landing<'a> {
    fn new(shared: &'a Shared, (lane, job): (usize, Job), buffer: &'a mut Vec<u8>) -> Self {
        buffer.resize(usize::try_from(shared.cut.block).unwrap_or(usize::MAX), 0);
        Self {
            shared,
            lane,
            job,
            block: job.index,
            filled: 0,
            buffer,
            file: None,
            failed: None,
            gave_way: false,
        }
    }

    /// Fetches the whole run; its bytes. A target may hand on less at once than it was asked for.
    fn fill(&mut self) -> Result<u64, TargetError> {
        let (shared, job) = (self.shared, self.job);
        let (start, _) = shared.cut.range(job.index);
        let (last, last_len) = shared.cut.range(job.index + job.count.max(1) - 1);
        let range = ByteRange { start, len: last + last_len - start };
        let mut came = 0;
        while came < range.len {
            shared.counts.requests.fetch_add(1, Ordering::Relaxed);
            shared.note(&shared.inner());
            let read = shared.target.fetch(&shared.remote, range.from(came), self)?;
            if read == 0 {
                return Err(TargetError::new(Problem::PastEnd, text!("copy.ends_early")));
            }
            came += read;
        }
        Ok(came)
    }

    /// Waits while what plays next comes (module doc, From the line to the file).
    fn give_way(&mut self) {
        let mut inner = self.shared.inner();
        while inner.flying.iter().any(|own| own.lane == self.lane && inner.gives_way(own)) {
            self.gave_way = true;
            inner = self.shared.wait(inner);
        }
    }

    /// Block [`Landing::block`] is whole: it goes to its file, and whoever waits for it hears it.
    fn land(&mut self) -> io::Result<()> {
        let (shared, cut, block) = (self.shared, self.shared.cut, self.block);
        let stretch = cut.stretch_of(block);
        let (number, file) = match &self.file {
            Some((own, number, file)) if *own == stretch => (*number, file),
            _ => {
                let (number, file) = shared.cache.file(stretch)?;
                (number, &self.file.insert((stretch, number, file)).2)
            }
        };
        let (start, _) = cut.range(block);
        write_at(file, self.buffer.get(..self.filled).unwrap_or_default(), {
            start - stretch * cut.stretch
        })?;
        let landed = shared.cache.stored(block, number, shared.inner().position());
        if !landed.is_kept {
            // Its file went for room while the run was on its way: the next block begins a new one.
            self.file = None;
        }
        let bytes = u64::try_from(self.filled).unwrap_or(0);
        shared.counts.fetched.fetch_add(bytes, Ordering::Relaxed);
        if self.job.why == Why::Ahead {
            shared.counts.read_ahead.fetch_add(bytes, Ordering::Relaxed);
        }
        let mut inner = shared.inner();
        if inner.closed || matches!(inner.trouble, Trouble::Ended(Ended::Replaced)) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let was_urgent = inner.is_urgent();
        if let Some(flight) = inner.flying.iter_mut().find(|flight| flight.lane == self.lane) {
            flight.next = block + 1;
        }
        let was_well = inner.trouble == Trouble::None;
        if !was_well && !matches!(inner.trouble, Trouble::Ended(_)) {
            inner.trouble = Trouble::None;
        }
        if landed.is_kept {
            inner.came(cut, block, number);
            inner.settle(Some(block), reach(shared));
        }
        inner.cramped |= !landed.gone.is_empty();
        for stretch in &landed.gone {
            inner.lose(cut, *stretch);
        }
        // Lanes rest until there is something new to fetch, or give way until what plays next is here.
        let goes_on = was_urgent && !inner.is_urgent();
        if was_well && landed.gone.is_empty() && landed.is_kept && !goes_on {
            shared.note(&inner);
        } else {
            shared.wake(&mut inner);
        }
        Ok(())
    }
}

impl Sink for Landing<'_> {
    fn room(&mut self) -> &mut [u8] {
        let len = usize::try_from(self.shared.cut.range(self.block).1).unwrap_or(usize::MAX);
        self.buffer.get_mut(self.filled..len).unwrap_or_default()
    }

    fn came(&mut self, count: usize) -> io::Result<()> {
        self.filled += count;
        self.shared.lives();
        self.give_way();
        let len = usize::try_from(self.shared.cut.range(self.block).1).unwrap_or(usize::MAX);
        if self.filled < len {
            return Ok(());
        }
        let landed = self.land();
        (self.block, self.filled) = (self.block + 1, 0);
        landed.map_err(|error| {
            let kind = error.kind();
            // A closed stream wrote what it had: there is nothing to report.
            self.failed = (kind != io::ErrorKind::Interrupted).then_some(error);
            kind.into()
        })
    }
}

fn write_at(file: &File, bytes: &[u8], at: u64) -> io::Result<()> {
    let mut written = 0;
    while let Some(rest) = bytes.get(written..).filter(|rest| !rest.is_empty()) {
        match file.seek_write(rest, at + u64::try_from(written).unwrap_or(0))? {
            0 => return Err(io::ErrorKind::WriteZero.into()),
            now => written += now,
        }
    }
    Ok(())
}

/// How far behind a flying block a landed one counts as early (`blocks`, In order): what the
/// lanes hold at once, each a full run.
fn reach(shared: &Shared) -> u64 {
    let lanes = u64::try_from(shared.env.setup.lanes.max(1)).unwrap_or(1);
    lanes.saturating_mul(shared.env.setup.run_blocks())
}

/// Takes a request that failed (module doc, Failures).
fn failed_at_the_target(shared: &Shared, inner: &mut Inner, error: &TargetError) {
    if inner.closed || matches!(inner.trouble, Trouble::Ended(_)) {
        return;
    }
    let now = shared.env.clock.now();
    let setup = &shared.env.setup;
    let ended = match error.problem {
        Problem::Replaced => Some(Ended::Replaced),
        Problem::Missing | Problem::PastEnd | Problem::Rejected => Some(Ended::Gone),
        _ if error.class() == ErrorClass::Later => {
            let (since, pause, until) = match inner.trouble {
                // Another lane failed in the same moment: one failure, one pause.
                Trouble::Retrying { since, pause, until } if now < until => (since, pause, until),
                Trouble::Retrying { since, pause, .. } if inner.is_awaited() => {
                    let pause =
                        (pause + pause).min(TimeSpan::from_hns(setup.patience.as_hns() / 2));
                    (since, pause, now + pause)
                }
                _ => (now, setup.first_retry, now + setup.first_retry),
            };
            let out_of_patience = inner.is_awaited() && now.since(since) >= setup.patience;
            if !out_of_patience {
                inner.trouble = Trouble::Retrying { since, pause, until };
            }
            out_of_patience.then_some(Ended::Lost)
        }
        _ if error.class() == ErrorClass::Unsupported => Some(Ended::Unusable),
        _ => Some(Ended::Refused),
    };
    inner.detail = Some(error.what.clone());
    if let Some(why) = ended {
        tracing::warn!("cloud stream: {why:?}: {error}");
        inner.trouble = Trouble::Ended(why);
        if why == Ended::Replaced {
            // Blocks of the object that was: no reader and no later view may read them.
            inner.lose_all();
            shared.cache.clear();
        }
    }
}
