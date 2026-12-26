//! The jobs on the worker threads (`crate::upload::work`), as the control thread sees them:
//! starting them, stopping them when a gate closed (module doc of `crate::upload`, step 4), and
//! taking each one's outcome when it ended.
//!
//! # Side by side
//! Clips go up several at a time, each on a worker thread of its own:
//! - up to [`CLIPS_AT_ONCE`] clips are in flight, whoever started them;
//! - a clip the user asked for does not wait for one of those places: up to
//!   [`CLIPS_AT_ONCE`] asked clips are in flight whatever else is, so "Upload now" starts at
//!   once beside a full row of automatic uploads, and its calls take the next free lane
//!   before theirs (`bsp_cloud::transfer::lanes`, First).
//!
//! What bounds the connections and the memory is not the number of clips but the lanes all of
//! them share ([`Shared::lanes`]); the user's rate limit is one budget for all of them
//! ([`Shared::budget`]).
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
//! # Two sets of connections
//! Automatic uploads, the measurement and the sweep use one target object, uploads by hand
//! another of the same bucket (`crate::upload::target`). `Target::hang_up` closes every
//! connection of its object, and a game must close the automatic uploads' connections at once
//! while the user's clip beside them goes on.
//!
//! # Stopping
//! [`stop`] tells the jobs it names to stop, hangs up their connections and wakes the lanes,
//! so a part that waits for one looks at its stop. One clip alone ([`Which::Clip`], the
//! user's "Stop upload") is told to stop without a hang-up, which would cut its neighbours
//! too: its parts end with their next read of the file's bytes.

use std::sync::Arc;
use std::thread::JoinHandle;

use bsp_addon::message::FromAddon;
use bsp_cloud::files;
use bsp_cloud::measure::{MeasureError, Steps};
use bsp_cloud::pace::{Budget, Progress};
use bsp_cloud::plan::FailedUpload;
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{ErrorClass, Problem, Target};
use bsp_cloud::transfer::Lanes;
use bsp_cloud::wait::StopSignal;
use bsp_i18n::{Kept, kept};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, ByteSize};
use bsp_store::library::ClipEntry;

use super::due::after;
use super::work::{self, Bench, Failure, Job, Outcome};
use super::{Control, SWEEP_EVERY, SWEEP_RETRY};

/// Clips in flight at once, and asked clips in flight at once (module doc, Side by side).
pub(crate) const CLIPS_AT_ONCE: usize = 8;

/// What every job of the process shares (module doc, Side by side).
pub(super) struct Shared {
    /// The connections the uploads may hold at once, and with them their memory.
    pub(super) lanes: Arc<Lanes>,
    /// The user's rate limit, one for all connections; made anew when the limit changes.
    pub(super) budget: Budget,
    /// The id of the next job.
    next: u64,
}

impl Shared {
    pub(super) fn new() -> Self {
        let lanes = Lanes::default().entering(|| {
            if let Err(error) = bsp_addon_kit::threads::lower_thread_priority() {
                tracing::debug!("A part's thread keeps normal priority: {error}");
            }
        });
        Self { lanes: Arc::new(lanes), budget: Budget::default(), next: 0 }
    }
}

/// A job on a worker thread.
pub(super) struct Running {
    /// What its outcome names it by.
    id: u64,
    /// The clip and its video's size; `None` for the sweep and a measurement. The size is the
    /// plan's: the status names it before the worker has opened the file.
    pub(super) clip: Option<(ClipId, ByteSize)>,
    /// The job measures the line.
    pub(super) measures: bool,
    /// The job is a clip the user asked for (`super::gates`, module doc).
    pub(super) by_hand: bool,
    /// When the job started, for the log.
    since: Timestamp,
    thread: JoinHandle<()>,
    target: Arc<S3Target>,
    stop: Arc<StopSignal>,
    pub(super) progress: Arc<Progress>,
    /// Where a measuring job stands (`super::measure`, The page).
    pub(super) steps: Arc<Steps>,
    /// The job was told to stop and its outcome is awaited.
    pub(super) stopping: bool,
}

impl Running {
    /// A clip that goes up and was not told to stop.
    pub(super) fn going(&self) -> Option<(ClipId, ByteSize)> {
        self.clip.filter(|_| !self.stopping)
    }

    /// The sweep or a measurement: a job that runs alone (module doc, Side by side).
    pub(super) const fn alone(&self) -> bool {
        self.clip.is_none()
    }
}

/// The jobs a stop names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    All,
    /// What the add-on started by itself: the clips due by their age, a measurement, the sweep.
    Automatic,
    /// The upload of one clip.
    Clip(ClipId),
}

/// Whether `clip` has a job, one that was told to stop included: its thread still holds the
/// clip's journal.
pub(super) fn flies(control: &Control, clip: ClipId) -> bool {
    control.running.iter().any(|running| running.clip.is_some_and(|(id, _)| id == clip))
}

/// Whether one more clip may start: `by_hand` for a clip the user asked for (module doc,
/// Side by side).
pub(super) fn has_place(control: &Control, by_hand: bool) -> bool {
    let clips = control.running.iter().filter(|running| running.clip.is_some());
    let taken = clips.filter(|running| !by_hand || running.by_hand).count();
    taken < CLIPS_AT_ONCE && !control.running.iter().any(Running::alone)
}

/// Starts the upload of `entry` on a worker thread of its own.
pub(super) fn start_clip(control: &mut Control, entry: &ClipEntry, by_hand: bool) {
    let how = if by_hand { ", asked for by the user" } else { "" };
    tracing::info!("Uploading clip {} ({}{how}).", entry.id, entry.size);
    start(control, Job::Clip(Box::new(entry.clone())), by_hand);
}

/// Starts `job` on a worker thread; `by_hand` for a clip the user asked for.
pub(super) fn start(control: &mut Control, job: Job, by_hand: bool) {
    let Some(live) = &control.live else { return };
    let target = if by_hand { live.by_hand.as_ref() } else { live.s3.as_ref().ok() };
    let Some(target) = target.map(Arc::clone) else { return };
    let (clip, measures) = match &job {
        Job::Sweep => (None, false),
        Job::Measure(wanted, _) => {
            tracing::info!("Measuring the line ({wanted:?}).");
            (None, true)
        }
        Job::Clip(entry) => (Some((entry.id, entry.size)), false),
    };
    let stop = Arc::new(StopSignal::on(control.timing.clone()));
    let progress = Arc::new(Progress::new());
    let steps = Arc::new(Steps::new());
    let id = control.shared.next;
    control.shared.next += 1;
    let bench = Bench {
        job: id,
        paths: control.paths.clone(),
        clock: Arc::clone(&control.clock),
        target: Arc::clone(&target),
        config: live.config.clone(),
        lanes: Arc::clone(&control.shared.lanes),
        budget: control.shared.budget.clone(),
        by_hand,
        stop: Arc::clone(&stop),
        progress: Arc::clone(&progress),
        steps: Arc::clone(&steps),
    };
    let (since, stopping) = (control.clock.now(), false);
    match work::start(job, bench, control.post.clone()) {
        Ok(thread) => control.running.push(Running {
            id,
            clip,
            measures,
            by_hand,
            since,
            thread,
            target,
            stop,
            progress,
            steps,
            stopping,
        }),
        Err(error) => tracing::error!("The upload thread did not start: {error}"),
    }
}

/// Tells the jobs `which` names to stop and hangs up their connections (module doc,
/// Stopping).
pub(super) fn stop(control: &mut Control, which: Which) {
    let mut hung_up: Vec<Arc<S3Target>> = Vec::new();
    let mut told = 0_usize;
    for running in &mut control.running {
        let named = match which {
            Which::All => true,
            Which::Automatic => !running.by_hand,
            Which::Clip(clip) => running.clip.is_some_and(|(id, _)| id == clip),
        };
        if !named || running.stopping {
            continue;
        }
        running.stop.stop();
        running.stopping = true;
        told += 1;
        let one_clip = matches!(which, Which::Clip(_));
        if !one_clip && !hung_up.iter().any(|target| Arc::ptr_eq(target, &running.target)) {
            running.target.hang_up();
            hung_up.push(Arc::clone(&running.target));
        }
    }
    if told > 0 {
        control.shared.lanes.wake();
        tracing::info!("{told} running job(s) stopped ({which:?}).");
    }
}

pub(super) fn halt(control: &mut Control, why: Kept) {
    stop(control, Which::All);
    control.halted = control.live.as_ref().map(|live| live.config.clone());
    control.board.problem(control.clock.wall_now(), why);
}

/// A new rate limit: a budget of its own for the jobs that start from here on.
pub(super) fn set_rate(control: &mut Control, rate: Option<Bitrate>) {
    control.shared.budget = Budget::new(rate, control.clock.now());
}

/// A measurement job ended without a failure: the limits hold what it found, when it
/// found something, and so does the add-on's settings file, which the app's settings page
/// reads. `job` is the time it took and the bytes it sent.
pub(super) fn measured(control: &mut Control, job: Option<(TimeSpan, u64)>) {
    if let Err(error) = files::save_settings(&control.paths, &control.cloud) {
        tracing::warn!("The line's measurement was not saved: {error}");
    }
    let limits = &control.cloud.network;
    control.gates.line.set_threshold(limits.quiet_line);
    if let (Some(found), Some((took, sent))) = (limits.measured, job) {
        let (upload, download) = (found.upload.as_bps(), found.download.map(Bitrate::as_bps));
        let (quiet, limit) = (limits.quiet_line.as_bps(), limits.rate_limit.map(Bitrate::as_bps));
        tracing::info!(
            "The line after {took} and {sent} bytes sent, in bit/s: upload {upload}, download \
             {download:?}; busy at {quiet}, rate limit {limit:?}."
        );
    }
}

/// The job `id` ended.
pub(super) fn finished(control: &mut Control, id: u64, outcome: Outcome) {
    let mut job = None;
    if let Some(at) = control.running.iter().position(|running| running.id == id) {
        let running = control.running.remove(at);
        job = Some((control.clock.now().since(running.since), running.progress.sent()));
        control.sent_before += running.progress.sent();
        if running.thread.join().is_err() {
            tracing::error!("The upload thread panicked.");
        }
    }
    let wall = control.clock.wall_now();
    match outcome {
        Outcome::Lost => {}
        Outcome::Measured(wanted, result) => {
            let limits = &mut control.cloud.network;
            match control.measuring.ended(wanted, result, limits, control.clock.now()) {
                Ok(()) => measured(control, job),
                Err(MeasureError::Target(error)) if error.class() == ErrorClass::Refused => {
                    halt(control, error.what);
                }
                Err(error) => {
                    control.board.problem(wall, kept!("speed.problem", error = error.words()));
                }
            }
        }
        Outcome::Swept(Ok(_)) => control.sweep_at = Some(after(wall, SWEEP_EVERY)),
        Outcome::Swept(Err(error)) => match error.class() {
            ErrorClass::Refused => halt(control, error.what),
            ErrorClass::Unsupported => control.sweep_at = Some(after(wall, SWEEP_EVERY)),
            // Stopped by a gate: due again once they open.
            _ if error.is(Problem::Stopped) => {}
            _ => {
                control.sweep_at = Some(after(wall, SWEEP_RETRY));
                control.board.problem(wall, error.what);
            }
        },
        Outcome::Clip { clip, result } => match result {
            Ok(stored) => {
                let (copy, kept) = (
                    if stored.verified { "verified" } else { "not verified" },
                    if stored.removed { "the video left this PC" } else { "the video stays" },
                );
                let (took, sent) = job.unwrap_or((TimeSpan::ZERO, 0));
                tracing::info!("Clip {clip} is up after {took} and {sent} bytes: {copy}, {kept}.");
                if stored.verified {
                    control.measuring.copy_came();
                }
                control.due.ended(clip, None);
                super::status::uploaded(&mut control.uploaded, clip);
                control.board.broadcast(&FromAddon::ClipChanged { clip: clip.to_string() });
            }
            Err(Failure::Stopped) => {}
            Err(Failure::Refused(why)) => halt(control, why),
            Err(Failure::Skipped { reason, retry_in }) => {
                control.board.problem(wall, reason.clone());
                let retry_after = after(wall, retry_in);
                control.due.ended(clip, Some(FailedUpload { clip, reason, retry_after }));
            }
        },
    }
}
