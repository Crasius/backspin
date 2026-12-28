//! Starting a job on a worker thread (`crate::upload::work`) and taking its outcome when it ended.
//! How many run side by side and what a stop reaches is the kit's row to say
//! (`bsp_addon_kit::uploads::jobs`).
//!
//! # Two sets of connections
//! Automatic uploads, the measurement and the sweep use one target object, uploads by hand
//! another of the same bucket (`crate::upload::target`). `Target::hang_up` closes every
//! connection of its object, and a game must close the automatic uploads' connections at once
//! while the user's clip beside them goes on.

use std::sync::Arc;

use bsp_addon::message::FromAddon;
use bsp_addon_kit::uploads::jobs::{BESIDE_AT_ONCE, What, Which};
use bsp_addon_kit::uploads::measure;
use bsp_cloud::files;
use bsp_cloud::measure::MeasureError;
use bsp_cloud::plan::FailedUpload;
use bsp_cloud::target::{ErrorClass, Problem, Target};
use bsp_i18n::Kept;
use bsp_model::time::TimeSpan;
use bsp_model::units::Bitrate;
use bsp_store::library::ClipEntry;

use super::due::after;
use super::work::{self, Bench, Failure, Job, Outcome};
use super::{Control, SWEEP_EVERY, SWEEP_RETRY};

/// Starts the upload of `entry` on a worker thread of its own.
pub(super) fn start_clip(control: &mut Control, entry: &ClipEntry, by_hand: bool) {
    let how = if by_hand { ", asked for by the user" } else { "" };
    tracing::info!("Uploading clip {} ({}{how}).", entry.id, entry.size);
    start(control, Job::Clip(Box::new(entry.clone())), by_hand);
}

/// Starts what changed beside videos that are up, as many as have room.
pub(super) fn start_beside(control: &mut Control) {
    let changed = control.due.behind.clips().iter();
    let changed = changed.filter(|(clip, _)| !control.row.flies(*clip)).take(BESIDE_AT_ONCE);
    for (clip, video) in changed.cloned().collect::<Vec<_>>() {
        if control.row.has_place_beside() {
            start(control, Job::Beside(clip, video), false);
        }
    }
}

/// Starts `job` on a worker thread; `by_hand` for a clip the user asked for.
pub(super) fn start(control: &mut Control, job: Job, by_hand: bool) {
    let Some(live) = &control.live else { return };
    let target = if by_hand { live.by_hand.as_ref() } else { live.s3.as_ref().ok() };
    let (Some(target), Some(address)) = (target.map(Arc::clone), live.address()) else { return };
    let what = match &job {
        Job::Sweep => What::Sweep,
        Job::Measure(wanted, _) => {
            tracing::info!("Measuring the line ({wanted:?}).");
            What::Measure
        }
        Job::Clip(entry) => What::Clip(entry.id, entry.size),
        Job::Beside(clip, _) => What::Beside(*clip),
    };
    let seat = control.row.seat(control.timing.clone(), by_hand);
    let bench = Bench {
        paths: control.paths.clone(),
        clock: Arc::clone(&control.clock),
        target: Arc::clone(&target),
        address,
        config: live.config.clone(),
        seat: seat.clone(),
    };
    let target: Arc<dyn Target> = target;
    match work::start(job, bench, control.post.clone()) {
        Ok(thread) => {
            control.row.started((seat, what), target, thread, control.clock.now());
        }
        Err(error) => tracing::error!("The upload thread did not start: {error}"),
    }
}

pub(super) fn halt(control: &mut Control, why: Kept) {
    control.row.stop(Which::All);
    control.halted = control.live.as_ref().map(|live| live.config.clone());
    control.board.problem(control.clock.wall_now(), why);
}

/// A measurement job ended without a failure: the limits hold what it found, when it
/// found something, and so does the add-on's settings file, which the app's settings page
/// reads. `job` is the time it took and the bytes it sent.
fn measured(control: &mut Control, job: Option<(TimeSpan, u64)>) {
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
    let ended = control.row.ended(id, control.clock.now());
    let job = ended.map(|ended| (ended.took, ended.sent));
    let size = ended.and_then(|ended| match ended.what {
        What::Clip(_, size) => Some(size.as_bytes()),
        _ => None,
    });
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
                Err(error) => control.board.problem(wall, measure::problem(&error)),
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
        Outcome::Beside { clip, result } => match result {
            Ok(()) => {
                tracing::info!("What changed beside clip {clip} is up.");
                control.due.behind.sent(clip);
            }
            Err(Failure::Stopped) => {}
            Err(Failure::Refused(why)) => halt(control, why),
            Err(Failure::Skipped { reason, retry_in }) => {
                let why = reason.source();
                tracing::warn!("What changed beside clip {clip} did not go up: {why}");
                control.due.behind.rests(clip, after(wall, retry_in), reason);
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
                if let (Some(size), Some(live)) = (size, &control.live) {
                    control.counting.went(&live.config.id, (clip, size), stored.verified);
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
