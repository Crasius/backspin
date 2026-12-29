//! The jobs of a storage's uploads on their worker threads, as its control thread sees them: which
//! may start, what they share, and what a stop reaches.
//!
//! # Side by side
//! Clips go up several at a time ([`Places::Several`]), each on a worker thread of its own:
//! - up to [`CLIPS_AT_ONCE`] clips are in flight, whoever started them;
//! - a clip the user asked for does not wait for one of those places: up to
//!   [`CLIPS_AT_ONCE`] asked clips are in flight whatever else is, so "Upload now" starts at
//!   once beside a full row of automatic uploads, and its calls take the next free lane
//!   before theirs (`bsp_cloud::transfer::lanes`, First).
//!
//! What bounds the connections and the memory is not the number of clips but the lanes all of
//! them share ([`Seat::lanes`]); the user's rate limit is one budget for all of them
//! ([`Seat::budget`]). A network share takes one job at a time ([`Places::One`]).
//!
//! The files beside a video that is up already (`crate::beside`) go in jobs of their own, up to
//! [`BESIDE_AT_ONCE`] next to the clips and never in one of their places: they are small, so a
//! backlog of clips does not hold a new title back for hours, and they hold back no clip. Where
//! the place takes one job at a time they go when nothing else does, and a clip the user asks for
//! ends the one that runs.
//!
//! A measurement of the line and the sweep run alone: neither starts while a clip is in
//! flight, and no clip starts while one of them runs. A measurement with clips beside it
//! would rate what they left of the line; the sweep aborts every unfinished upload no journal
//! names, and an upload that began after it read the journals would be one of them. While one
//! of the two is due, no further automatic clip starts, so the clips in flight run out and it
//! gets its turn.
//!
//! [`CLIPS_AT_ONCE`] is our own: a clip below the part size is one request, so eight of them
//! at once are eight connections, which carry 8 x 121 Mbit/s at the rate one connection had
//! in a measurement against a real bucket; larger clips fill the sixteen lanes
//! with their parts whatever their number.
//!
//! # Stopping
//! [`Row::stop`] tells the jobs it names to stop, hangs up their connections and wakes the lanes,
//! so a part that waits for one looks at its stop. `Target::hang_up` closes every connection of
//! its object, so one that a job which goes on uses too is not hung up: the stopped upload's parts
//! then end with their next read of the file's bytes. That decides how a storage makes its targets:
//! the uploads by hand need another object than the automatic ones, because a game closes the
//! connections of these at once while the user's clip beside them goes on.

use std::sync::Arc;
use std::thread::JoinHandle;

use bsp_cloud::measure::Steps;
use bsp_cloud::pace::{Budget, Pace, Progress};
use bsp_cloud::target::Target;
use bsp_cloud::transfer::{Lanes, Transfer};
use bsp_cloud::wait::{StopSignal, Timing};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, ByteSize};

/// Clips in flight at once, and asked clips in flight at once (module doc, Side by side).
pub const CLIPS_AT_ONCE: usize = 8;

/// Clips whose changed files go up at once (module doc, Side by side; our own).
pub const BESIDE_AT_ONCE: usize = 2;

/// How many clips the place takes at once (module doc, Side by side).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Places {
    One,
    Several,
}

/// What a job does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The upload of a clip. The size is its video's by the plan: the status names it before the
    /// worker has opened the file.
    Clip(ClipId, ByteSize),
    /// The changed files of a clip that is up (`crate::beside`).
    Beside(ClipId),
    /// The sweep of unfinished uploads.
    Sweep,
    /// A measurement of the line.
    Measure,
}

/// What a worker gets for its job from the row it runs in.
#[derive(Clone)]
pub struct Seat {
    /// What the job's outcome names it by.
    pub job: u64,
    /// The job is a clip the user asked for (`super::gates`, module doc): its calls take the next
    /// free lane.
    pub by_hand: bool,
    /// The connections every job shares.
    pub lanes: Arc<Lanes>,
    /// The user's rate limit, one for all connections.
    pub budget: Budget,
    pub stop: Arc<StopSignal>,
    pub progress: Arc<Progress>,
    /// Where a measuring job stands (`super::measure`, The page).
    pub steps: Arc<Steps>,
}

impl Seat {
    /// The pace of the job's bytes: the shared budget, and the job's stop.
    pub fn pace<'a>(&'a self, clock: &'a dyn Clock) -> Pace<'a> {
        Pace::sharing(clock, &*self.stop, &self.budget)
    }

    /// The job's transfers to `target` on the shared lanes.
    pub fn transfer<'a>(&'a self, target: &'a dyn Target, pace: &'a Pace<'a>) -> Transfer<'a> {
        Transfer::new(target, pace, &self.progress).sharing(Arc::clone(&self.lanes), self.by_hand)
    }
}

/// A job on a worker thread.
pub struct Running {
    seat: Seat,
    what: What,
    /// When the job started, for the log.
    since: Timestamp,
    thread: JoinHandle<()>,
    target: Arc<dyn Target>,
    /// The job was told to stop and its outcome is awaited.
    stopping: bool,
}

impl Running {
    pub const fn what(&self) -> What {
        self.what
    }

    /// The clip the job sends and its size.
    pub const fn clip(&self) -> Option<(ClipId, ByteSize)> {
        match self.what {
            What::Clip(clip, size) => Some((clip, size)),
            What::Beside(_) | What::Sweep | What::Measure => None,
        }
    }

    /// A clip that goes up and was not told to stop.
    pub fn going(&self) -> Option<(ClipId, ByteSize)> {
        self.clip().filter(|_| !self.stopping)
    }

    /// An upload that was not told to stop: a clip's or that of the files beside one.
    pub fn uploads(&self) -> bool {
        !self.stopping && !self.is_alone()
    }

    /// The sweep or a measurement: a job that runs alone (module doc, Side by side).
    pub const fn is_alone(&self) -> bool {
        matches!(self.what, What::Sweep | What::Measure)
    }

    pub const fn is_by_hand(&self) -> bool {
        self.seat.by_hand
    }

    pub const fn is_stopping(&self) -> bool {
        self.stopping
    }

    pub fn progress(&self) -> &Progress {
        &self.seat.progress
    }

    pub fn steps(&self) -> &Steps {
        &self.seat.steps
    }
}

/// The jobs a stop names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    All,
    /// What the storage started by itself: the clips due by their age and the files beside a video, a
    /// measurement, the sweep.
    Automatic,
    /// The changed files beside a video.
    Beside,
    /// The upload of one clip.
    Clip(ClipId),
}

impl Which {
    fn names(self, job: &Running) -> bool {
        match self {
            Self::All => true,
            Self::Automatic => !job.is_by_hand(),
            Self::Beside => matches!(job.what, What::Beside(_)),
            Self::Clip(clip) => job.clip().is_some_and(|(id, _)| id == clip),
        }
    }
}

/// A job that ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub what: What,
    pub took: TimeSpan,
    /// The bytes it handed to the target.
    pub sent: u64,
}

/// The jobs on worker threads, in the order they started, and what they share (module doc).
pub struct Row {
    places: Places,
    jobs: Vec<Running>,
    lanes: Arc<Lanes>,
    rate: Option<Bitrate>,
    /// Made anew when the limit changes.
    budget: Budget,
    /// The id of the next job.
    next: u64,
    /// Bytes handed to the target by the jobs that ended.
    sent_before: u64,
}

impl Row {
    pub fn new(places: Places) -> Self {
        let lanes = Lanes::default().entering(|| {
            if let Err(error) = crate::threads::lower_thread_priority() {
                tracing::debug!("A part's thread keeps normal priority: {error}");
            }
        });
        Self {
            places,
            jobs: Vec::new(),
            lanes: Arc::new(lanes),
            rate: None,
            budget: Budget::default(),
            next: 0,
            sent_before: 0,
        }
    }

    pub fn jobs(&self) -> &[Running] {
        &self.jobs
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Whether `clip` has a job, one that was told to stop included: its thread still holds the
    /// clip's journal, or changes its copy.
    pub fn flies(&self, clip: ClipId) -> bool {
        self.jobs.iter().any(|job| match job.what {
            What::Clip(id, _) | What::Beside(id) => id == clip,
            What::Sweep | What::Measure => false,
        })
    }

    /// Whether a job that runs alone does.
    pub fn is_alone(&self) -> bool {
        self.jobs.iter().any(Running::is_alone)
    }

    /// Whether one more clip may start: `by_hand` for a clip the user asked for (module doc,
    /// Side by side).
    pub fn has_place(&self, by_hand: bool) -> bool {
        if self.places == Places::One {
            return self.jobs.is_empty();
        }
        let clips = self.jobs.iter().filter(|job| job.clip().is_some());
        let taken = clips.filter(|job| !by_hand || job.is_by_hand()).count();
        taken < CLIPS_AT_ONCE && !self.is_alone()
    }

    /// Whether the changed files of one more clip may go (module doc, Side by side).
    pub fn has_place_beside(&self) -> bool {
        if self.places == Places::One {
            return self.jobs.is_empty();
        }
        let taken = self.jobs.iter().filter(|job| matches!(job.what, What::Beside(_))).count();
        taken < BESIDE_AT_ONCE && !self.is_alone()
    }

    /// The bytes every job handed to the target so far, for the quiet line's rule.
    pub fn own_sent(&self) -> u64 {
        self.sent_before + self.jobs.iter().map(|job| job.progress().sent()).sum::<u64>()
    }

    /// The user's rate limit is `rate`: another one than before stops every job, and a budget of
    /// its own holds for those that start from here on, each clip from its journal.
    pub fn set_rate(&mut self, rate: Option<Bitrate>, now: Timestamp) {
        if rate == self.rate {
            return;
        }
        self.stop(Which::All);
        self.rate = rate;
        self.budget = Budget::new(rate, now);
    }

    /// What the next job works with; its waits follow `timing`.
    pub fn seat(&mut self, timing: Timing, by_hand: bool) -> Seat {
        let job = self.next;
        self.next += 1;
        Seat {
            job,
            by_hand,
            lanes: Arc::clone(&self.lanes),
            budget: self.budget.clone(),
            stop: Arc::new(StopSignal::on(timing)),
            progress: Arc::new(Progress::new()),
            steps: Arc::new(Steps::new()),
        }
    }

    /// The job of `seat` runs on `thread` against `target` since `now`.
    pub fn started(
        &mut self,
        (seat, what): (Seat, What),
        target: Arc<dyn Target>,
        thread: JoinHandle<()>,
        now: Timestamp,
    ) {
        self.jobs.push(Running { seat, what, since: now, thread, target, stopping: false });
    }

    /// Tells the jobs `which` names to stop and hangs up their connections (module doc,
    /// Stopping).
    pub fn stop(&mut self, which: Which) {
        let mut told: Vec<Arc<dyn Target>> = Vec::new();
        for job in &mut self.jobs {
            if job.stopping || !which.names(job) {
                continue;
            }
            job.seat.stop.stop();
            job.stopping = true;
            told.push(Arc::clone(&job.target));
        }
        if told.is_empty() {
            return;
        }
        tracing::info!("{} running job(s) stopped ({which:?}).", told.len());
        while let Some(target) = told.pop() {
            told.retain(|other| !Arc::ptr_eq(other, &target));
            let goes_on = |job: &Running| !job.stopping && Arc::ptr_eq(&job.target, &target);
            if !self.jobs.iter().any(goes_on) {
                target.hang_up();
            }
        }
        self.lanes.wake();
    }

    /// The outcome of `job` came: its thread is over. `None` for a job the row does not have.
    pub fn ended(&mut self, job: u64, now: Timestamp) -> Option<Ended> {
        let at = self.jobs.iter().position(|running| running.seat.job == job)?;
        let running = self.jobs.remove(at);
        let sent = running.progress().sent();
        self.sent_before += sent;
        if running.thread.join().is_err() {
            tracing::error!("The thread of an upload panicked.");
        }
        Some(Ended { what: running.what, took: now.since(running.since), sent })
    }

    /// The program ends: every job stops and is waited for.
    pub fn end(&mut self) {
        self.stop(Which::All);
        for running in self.jobs.drain(..) {
            if running.thread.join().is_err() {
                tracing::error!("The thread of an upload panicked.");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Timestamp = Timestamp::from_hns(1);

    /// A target that only counts its hang-ups.
    fn target() -> Arc<bsp_cloud::target::fake::FakeTarget> {
        Arc::new(bsp_cloud::target::fake::FakeTarget::new())
    }

    fn start(row: &mut Row, clip: u128, by_hand: bool, target: &Arc<dyn Target>) -> u64 {
        let seat = row.seat(Timing::Speed(1), by_hand);
        let what = What::Clip(ClipId::from_u128(clip), ByteSize::from_bytes(1));
        put(row, seat, what, target)
    }

    fn put(row: &mut Row, seat: Seat, what: What, target: &Arc<dyn Target>) -> u64 {
        let job = seat.job;
        let thread = std::thread::spawn(|| ());
        row.started((seat, what), Arc::clone(target), thread, NOW);
        job
    }

    /// Eight clips fill the row, one the user asked for starts beside them, and a place for one job
    /// takes no second.
    #[test]
    fn eight_clips_go_at_once_and_an_asked_one_beside_them() {
        let target: Arc<dyn Target> = target();
        let mut row = Row::new(Places::Several);
        for clip in 0..8 {
            assert!(row.has_place(false), "clip {clip}");
            start(&mut row, clip, false, &target);
        }
        assert!(!row.has_place(false) && row.has_place(true));
        start(&mut row, 9, true, &target);
        assert!(row.flies(ClipId::from_u128(9)) && row.has_place(true));

        let mut one = Row::new(Places::One);
        assert!(one.has_place(false));
        start(&mut one, 1, false, &target);
        assert!(!one.has_place(false) && !one.has_place(true));
    }

    /// The files beside two clips go next to a full row of clips and take no clip's place; the clip
    /// itself waits for them, and a place for one job takes them only while nothing else goes.
    #[test]
    fn the_files_beside_a_video_take_no_place_of_a_clip() {
        let target: Arc<dyn Target> = target();
        let mut row = Row::new(Places::Several);
        for clip in 0..7 {
            start(&mut row, clip, false, &target);
        }
        for clip in [20, 21] {
            assert!(row.has_place_beside());
            let seat = row.seat(Timing::Speed(1), false);
            put(&mut row, seat, What::Beside(ClipId::from_u128(clip)), &target);
        }
        assert!(!row.has_place_beside() && row.has_place(false) && !row.is_alone());
        assert!(row.flies(ClipId::from_u128(20)));
        row.stop(Which::Beside);
        assert_eq!(row.jobs().iter().filter(|job| job.is_stopping()).count(), 2, "no clip");

        let mut one = Row::new(Places::One);
        assert!(one.has_place_beside());
        start(&mut one, 1, false, &target);
        assert!(!one.has_place_beside());
    }

    /// A stop hangs up a target once, and not at all while a job that goes on uses it.
    #[test]
    fn a_stop_cuts_no_connection_of_a_job_that_goes_on() {
        let (shared, own) = (target(), target());
        let (automatic, by_hand): (Arc<dyn Target>, Arc<dyn Target>) =
            (Arc::clone(&shared) as _, Arc::clone(&own) as _);
        let mut row = Row::new(Places::Several);
        let first = start(&mut row, 1, false, &automatic);
        start(&mut row, 2, false, &automatic);
        start(&mut row, 3, false, &automatic);
        start(&mut row, 4, true, &by_hand);
        row.stop(Which::Clip(ClipId::from_u128(1)));
        assert_eq!((shared.hang_ups(), own.hang_ups()), (0, 0), "its neighbours go on");
        assert!(row.ended(first, NOW).is_some() && row.ended(first, NOW).is_none());
        row.stop(Which::Automatic);
        assert_eq!((shared.hang_ups(), own.hang_ups()), (1, 0));
        row.stop(Which::All);
        assert_eq!((shared.hang_ups(), own.hang_ups()), (1, 1), "each is told once");
    }

    /// The same limit again leaves the jobs alone; another one stops them.
    #[test]
    fn another_rate_limit_starts_the_jobs_anew() {
        let target: Arc<dyn Target> = target();
        let mut row = Row::new(Places::Several);
        row.set_rate(Some(Bitrate::from_mbps(8)), NOW);
        start(&mut row, 1, false, &target);
        row.set_rate(Some(Bitrate::from_mbps(8)), NOW);
        assert!(!row.jobs()[0].is_stopping());
        row.set_rate(None, NOW);
        assert!(row.jobs()[0].is_stopping());
    }
}
