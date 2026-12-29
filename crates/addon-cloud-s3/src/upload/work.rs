//! The workers: each job on a thread of its own (crate doc, Threads).
//!
//! A job is one clip, what changed beside a video that is up (`bsp_addon_kit::beside`), the sweep
//! of unfinished uploads no journal names, or a measurement of the line
//! (`bsp_addon_kit::uploads::measure`). Several clips run side by side, the last two alone
//! (`bsp_addon_kit::uploads::jobs`). The control thread starts a job once every gate is open and
//! ends it through the job's stop signal and `Target::hang_up`; the job's last act is its
//! [`Outcome`] in the control thread's mailbox, under the job's id.
//!
//! # One clip
//! 0. The clip's picture is made beside it when it has none or a stale one ([`keep_picture`]),
//!    while its video is here: a clip only on its copy never gets one after, since nothing decodes
//!    a copy for a picture, and its card showed the poster for good. Before the upload, so the
//!    copy's picture object is current too.
//! 1. `Transfer::upload_clip`: the video through its journal, its parts side by side on the
//!    lanes every job shares, a long recording's layout object, then the picture, the input
//!    track and the sidecar (`bsp_cloud::transfer`). Failures that may pass are waited out in there. The
//!    pace takes its bytes from the one budget of the user's rate limit.
//! 2. The copy goes into the clip's sidecar on this PC. The sidecar is read again first, so a
//!    title or a tag the user set while the clip went up stays.
//!    The input track of a video before this one goes from the bucket.
//! 3. The journal is removed: from here on the sidecar says that the clip is up.
//! 4. For a target set to remove, the video is deleted from this PC for good (not recycled: the
//!    point is the disk space) when `bsp_cloud::transfer::release_video` finds every condition to
//!    hold. A video that stays is no failure: the copy is recorded, and the log says why the file
//!    stayed. Before the video goes its timeline strip is kept on this PC ([`keep_strip`]), so the
//!    app shows the clip's timeline and hover preview without the network; a strip that cannot be
//!    made (the GPU's decoder refuses the clip) holds nothing up, the app makes it from the copy
//!    later. The video of a clip the app moves between two places
//!    (`bsp_store::library::clip_move`) stays: the move takes the one it fetched away itself.
//!
//! A crash after step 1 finds the journal with every part and the object on the target; the
//! next try checks the object instead of sending it again. A crash after step 2 leaves a
//! journal that the next start of this clip, which is not due any more, never reads; the sweep
//! does not need it either, because a finished upload is not listed as unfinished.
//!
//! # What a failure leads to
//! [`Failure`]: a stop leaves everything for the resume; refused keys or a missing bucket
//! stop the target until the user tests the connection again; everything else skips the
//! clip for a while, by what failed ([`skip_for`]). A failure that may pass (no answer, a
//! connection cut off, a busy target) is waited out inside the transfer up to
//! `bsp_cloud::transfer::TRIES` tries of one call; one that outlasts them frees the clip's
//! place and lanes and puts the clip back to wait for [`SETTLE`], with its journal and its
//! upload at the target kept, so its next try resumes where it stopped
//! (`bsp_cloud::transfer::retry`, Giving up).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use bsp_addon_kit::beside::{self, Sender, drop_old_input};
use bsp_addon_kit::library::leaves_after_upload;
use bsp_addon_kit::uploads::jobs::Seat;
use bsp_addon_kit::uploads::line::Address;
use bsp_addon_kit::uploads::measure::{self, Found, Tools, Wanted};
use bsp_cloud::CloudCopy;
use bsp_cloud::files;
use bsp_cloud::journal;
use bsp_cloud::measure::{KnownCopy, MeasureError, clear_leftovers};
use bsp_cloud::plan::SETTLE;
use bsp_cloud::settings::{AfterUpload, CloudTarget};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{ErrorClass, TargetError};
use bsp_cloud::transfer::retry::CLIP_SKIP;
use bsp_cloud::transfer::{ClipUpload, TransferError, release_video, sweep_leftovers};
use bsp_decode::stills::{RgbaImage, StillError};
use bsp_i18n::{Kept, kept};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan};
use bsp_store::AppPaths;
use bsp_store::library::picture::{Moment, PICTURE_WIDTH, Stamp};
use bsp_store::library::{self, ClipEntry, CopyPatch, input, picture, strip};

use crate::mailbox::{Mail, Post};

/// A clip whose file could not be read, or whose sidecar could not be written, is tried again
/// after this (our own: another program holds the file, the disk is full).
pub(crate) const FILE_SKIP: TimeSpan = TimeSpan::from_secs(3600);

/// What a job works with.
pub(crate) struct Bench {
    pub(crate) paths: AppPaths,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) target: Arc<S3Target>,
    /// Where the bucket is, for a measurement.
    pub(crate) address: Address,
    pub(crate) config: CloudTarget,
    /// The job's place in the row of jobs: what they share, its stop and its progress.
    pub(crate) seat: Seat,
}

pub(crate) enum Job {
    /// Abort the unfinished uploads no journal names.
    Sweep,
    Clip(Box<ClipEntry>),
    /// Send what changed beside the video of a clip, which is or was at this path.
    Beside(ClipId, PathBuf),
    /// Measure the line; the copy is the one the download rate is read from.
    Measure(Wanted, Option<KnownCopy>),
}

/// How a job ended.
pub(crate) enum Outcome {
    /// How many unfinished uploads the sweep aborted.
    Swept(Result<u32, TargetError>),
    Clip {
        clip: ClipId,
        result: Result<Stored, Failure>,
    },
    Beside {
        clip: ClipId,
        result: Result<(), Failure>,
    },
    Measured(Wanted, Result<Found, MeasureError>),
    /// The worker thread ended without an outcome: it panicked.
    Lost,
}

/// Sends the job's outcome, or [`Outcome::Lost`] when the thread unwinds before it has one,
/// so the control thread never waits for a job that is gone.
struct LastWord {
    job: u64,
    post: Post,
    said: bool,
}

impl LastWord {
    fn say(&mut self, outcome: Outcome) {
        self.said = true;
        self.post.send(Mail::Done { job: self.job, outcome });
    }
}

impl Drop for LastWord {
    fn drop(&mut self) {
        if !self.said {
            self.post.send(Mail::Done { job: self.job, outcome: Outcome::Lost });
        }
    }
}

/// A clip that is up and recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) verified: bool,
    /// The video was deleted from this PC.
    pub(crate) removed: bool,
}

/// Why a clip is not up (module doc, What a failure leads to).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Stopped,
    /// The target refuses the keys or is not where the settings say.
    Refused(Kept),
    Skipped {
        reason: Kept,
        retry_in: TimeSpan,
    },
}

/// Starts `job` on a worker thread of its own; its outcome arrives as [`Mail::Done`].
pub(crate) fn start(job: Job, bench: Bench, post: Post) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name("bsp-upload".to_owned()).spawn(move || {
        let mut last = LastWord { job: bench.seat.job, post, said: false };
        if let Err(error) = bsp_addon_kit::threads::begin_background_mode() {
            tracing::warn!("The upload thread reads at normal I/O priority: {error}");
        }
        last.say(run(job, &bench));
    })
}

/// Does `job` on this thread.
pub(crate) fn run(job: Job, bench: &Bench) -> Outcome {
    match job {
        Job::Sweep => Outcome::Swept(sweep(bench)),
        Job::Clip(entry) => Outcome::Clip { clip: entry.id, result: upload(bench, &entry) },
        Job::Beside(clip, video) => Outcome::Beside { clip, result: send_beside(bench, &video) },
        Job::Measure(wanted, copy) => {
            let tools = Tools {
                target: &*bench.target,
                address: &bench.address,
                clock: &*bench.clock,
                seat: &bench.seat,
                one_part_each: false,
            };
            Outcome::Measured(wanted, measure::run(&tools, wanted, copy.as_ref()))
        }
    }
}

/// Aborts the unfinished uploads no journal names or whose journal is too old to resume, and
/// what a stopped measurement left: that one by its object's name, which every target lists
/// (`bsp_cloud::transfer::leftovers`).
fn sweep(bench: &Bench) -> Result<u32, TargetError> {
    let journals = files::journals_dir(&bench.paths);
    let aborted = sweep_leftovers(&*bench.target, &journals, bench.clock.wall_now())?;
    Ok(aborted + clear_leftovers(&*bench.target)?)
}

/// Sends what changed beside `video` (`bsp_addon_kit::beside`).
fn send_beside(bench: &Bench, video: &Path) -> Result<(), Failure> {
    let sender = Sender {
        addon: &AddonId::cloud_s3(),
        target_id: &bench.config.id,
        target: &*bench.target,
        clock: &*bench.clock,
        seat: &bench.seat,
        checksum: stores_checksum(&bench.config),
        // A key names one object for good: none is replaced by another.
        stays_in_use: &|_object| false,
    };
    beside::send(&sender, video).map_err(|error| failure_of(&error))
}

/// Whether the bucket stores the whole object's CRC64NVME, by its last connection test.
fn stores_checksum(config: &CloudTarget) -> bool {
    config.last_check.is_some_and(|check| check.stores_crc64nvme)
}

fn upload(bench: &Bench, entry: &ClipEntry) -> Result<Stored, Failure> {
    let pace = bench.seat.pace(&*bench.clock);
    let transfer = bench.seat.transfer(&*bench.target, &pace);
    let journal = files::journal_file(&bench.paths, entry.id);
    if let Some(folder) = journal.parent()
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        return Err(file_failure(kept!("work.no_journal", error = error.to_string())));
    }
    keep_picture(&*bench.clock, entry, "the upload");
    let picture = picture::picture_path(&entry.video_path);
    let input = input::input_path(&entry.video_path);
    let has_input = !entry.sidecar.input_removed && input.is_file();
    let mut copy = transfer
        .upload_clip(&ClipUpload {
            clip: entry.id,
            target: &bench.config.id,
            video: &entry.video_path,
            picture: picture.is_file().then_some(picture.as_path()),
            input: has_input.then_some(input.as_path()),
            sidecar: &entry.sidecar_path,
            recording: entry.sidecar.kind == ClipKind::Recording,
            journal: &journal,
            checksum: stores_checksum(&bench.config),
        })
        .map_err(|error| failure_of(&error))?;
    let verified = copy.verified;
    let before = CloudCopy::on(&entry.sidecar, &bench.config.id);
    drop_old_input(&*bench.target, (entry, before.as_ref()), &mut copy);
    let recorded = record(entry, copy, &bench.config.name)
        .map_err(|error| file_failure(kept!("work.no_sidecar", error = error.to_string())))?;
    if let Err(error) = journal::remove(&journal) {
        tracing::warn!("The journal of clip {} stays: {error}", entry.id);
    }
    let removed = verified && release(bench, &recorded);
    Ok(Stored { verified, removed })
}

/// Writes `copy` into the clip's sidecar as it is on the disk now, under the clip's lock, with
/// the target's name `label` as the place the library shows (module doc, step 2).
fn record(entry: &ClipEntry, copy: CloudCopy, label: &str) -> io::Result<ClipEntry> {
    let patch = CopyPatch::Record(copy.into_copy(label));
    library::patch_copy(&entry.sidecar_path, entry.id, &patch)?;
    library::read_entry(&entry.video_path)
}

/// Takes the video off this PC when the target is set to remove and the copy allows it.
fn release(bench: &Bench, entry: &ClipEntry) -> bool {
    let still = |now: &ClipEntry| leaves_after_upload(&bench.paths, bench.config.after_upload, now);
    if !still(entry) {
        return false;
    }
    keep_strip(&bench.paths, entry);
    let why = "the upload is verified and the target is set to remove";
    let rule = (AfterUpload::Remove, &still as _);
    match release_video(&*bench.target, &bench.config.id, rule, entry, why) {
        Ok(()) => true,
        Err(kept) => {
            tracing::info!("The video of clip {} stays on this PC: {kept}", entry.id);
            false
        }
    }
}

/// Keeps the timeline strip of `entry` on this PC while its video is still here (module doc,
/// step 4): [`strip::KEPT_CELLS`] keyframes on the GPU's decoder (`bsp_decode::stills`),
/// once per clip. A clip the GPU refuses keeps no strip, and the move goes on.
pub(crate) fn keep_strip(paths: &AppPaths, entry: &ClipEntry) {
    keep_strip_with(paths, entry, |video| {
        bsp_decode::stills::filmstrip(video, strip::KEPT_CELLS, strip::KEPT_HEIGHT)
    });
}

/// Makes the picture of `entry` beside it on the GPU's decoder when it has none or a
/// stale one, for `by` (module doc, step 0); a failure of it is logged, never raised: the upload
/// and the move go on, and the card shows the poster.
pub(crate) fn keep_picture(clock: &dyn Clock, entry: &ClipEntry, by: &str) {
    keep_picture_with(clock, entry, by, |video, moment| {
        bsp_decode::stills::thumbnail(video, moment.at, moment.earliest, PICTURE_WIDTH)
    });
}

/// [`keep_picture`] with the frame `still` makes of the video at a moment.
fn keep_picture_with(
    clock: &dyn Clock,
    entry: &ClipEntry,
    by: &str,
    still: impl FnOnce(&Path, Moment) -> Result<RgbaImage, StillError>,
) {
    let stamp = Stamp::of(entry);
    if picture::read_stored(&entry.video_path, stamp).is_some() {
        return;
    }
    let started = clock.now();
    let made = still(&entry.video_path, stamp.moment).map_err(io::Error::other).and_then(|image| {
        picture::log_made(entry.id, &entry.video_path, stamp, by, clock.now() - started);
        let jpeg = picture::encode(image.width, image.height, &image.pixels, stamp)?;
        picture::write_picture(&entry.video_path, &jpeg)
    });
    if let Err(error) = made {
        tracing::info!("No picture of clip {} is made: {error}", entry.id);
    }
}

/// [`keep_strip`] with the pictures `cells` makes of the video; a failure of it is logged, never
/// raised.
fn keep_strip_with(
    paths: &AppPaths,
    entry: &ClipEntry,
    cells: impl FnOnce(&Path) -> Result<Vec<RgbaImage>, StillError>,
) {
    let kept = paths.kept_strips_dir().and_then(|dir| {
        let cells = cells(&entry.video_path).map_err(io::Error::other)?;
        let (width, height) = cells.first().map_or((0, 0), |cell| (cell.width, cell.height));
        let pixels: Vec<&[u8]> = cells.iter().map(|cell| cell.pixels.as_slice()).collect();
        let joined = strip::Strip::join(width, height, &pixels)
            .ok_or_else(|| io::Error::other("the strip's cells differ in size"))?;
        strip::write(&dir, entry.id, entry.size.as_bytes(), &joined)
    });
    match kept {
        Ok(bytes) => tracing::info!("The strip of clip {} is kept: {bytes} bytes", entry.id),
        Err(error) => tracing::info!("No strip of clip {} is kept: {error}", entry.id),
    }
}

fn failure_of(error: &TransferError) -> Failure {
    let class = match error {
        TransferError::Stopped => return Failure::Stopped,
        TransferError::Target(error) => Some(error.class()),
        _ => None,
    };
    if class == Some(ErrorClass::Refused) {
        return Failure::Refused(error.words());
    }
    Failure::Skipped { reason: error.words().sentence(), retry_in: skip_for(error) }
}

/// How long a clip that failed with `error` is left alone.
fn skip_for(error: &TransferError) -> TimeSpan {
    match error {
        // The plan holds a changed video back for as long anyway.
        TransferError::FileChanged => SETTLE,
        TransferError::File { .. } => FILE_SKIP,
        // A failure that may pass outlasted its tries inside the transfer (module doc).
        TransferError::Target(error) if error.class() == ErrorClass::Later => SETTLE,
        TransferError::Target(_) | TransferError::WrongCopy(_) | TransferError::Stopped => {
            CLIP_SKIP
        }
    }
}

const fn file_failure(reason: Kept) -> Failure {
    Failure::Skipped { reason, retry_in: FILE_SKIP }
}

#[cfg(test)]
mod tests {
    use bsp_cloud::target::Problem;
    use bsp_cloud::verify::Mismatch;
    use bsp_media::test_support::{TempDir, write_clip};
    use bsp_model::clip::Sidecar;
    use bsp_model::time::{ManualClock, Timestamp, WallTime};

    use super::*;

    fn target(problem: Problem) -> TransferError {
        TransferError::Target(TargetError::new(problem, "the bucket said no"))
    }

    #[test]
    fn a_failure_stops_the_target_skips_the_clip_or_leaves_it_for_the_resume() {
        assert_eq!(failure_of(&TransferError::Stopped), Failure::Stopped);
        for refused in [Problem::KeysRefused, Problem::NoBucket, Problem::BadSetup] {
            assert_eq!(
                failure_of(&target(refused)),
                Failure::Refused("the bucket said no".into()),
                "{refused:?}"
            );
        }
        let skipped = |error: &TransferError| match failure_of(error) {
            Failure::Skipped { reason, retry_in } => (reason.said(), retry_in),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            skipped(&target(Problem::Rejected)),
            ("The bucket said no.".to_owned(), CLIP_SKIP),
            "a clip the target will not take: a day"
        );
        assert_eq!(skipped(&target(Problem::Unsupported)).1, CLIP_SKIP);
        assert_eq!(skipped(&TransferError::WrongCopy(Mismatch::Size)).1, CLIP_SKIP);
        assert_eq!(skipped(&TransferError::FileChanged).1, SETTLE, "as long as the plan waits");
        let locked = TransferError::File {
            what: "open the file".into(),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        };
        assert_eq!(skipped(&locked).1, FILE_SKIP);
        assert_eq!(skipped(&target(Problem::Busy)).1, SETTLE);
    }

    /// A clip of the fixture on a temp disk: its entry and the folders around it.
    fn clip_on_disk(name: &str) -> (TempDir, AppPaths, ClipEntry) {
        let dir = TempDir::new(name);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let video = dir.join("clip.mp4");
        write_clip(&video, &[], None);
        let mut sidecar: Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .unwrap();
        // An id of this process: the clip's lock is named by it and shared by the whole session.
        sidecar.id = ClipId::from_u128(u128::from(std::process::id()) << 64);
        library::write_new(&sidecar, &video).unwrap();
        let entry = library::read_entry(&video).unwrap();
        (dir, paths, entry)
    }

    /// The strip of a clip is made by the GPU's decoder; the pattern backend stands in for it.
    #[test]
    fn the_kept_strip_is_made_by_the_gpu_decoder() {
        let (_dir, paths, entry) = clip_on_disk("s3-strip-kept");
        keep_strip(&paths, &entry);
        let dir = paths.kept_strips_dir().unwrap();
        assert!(strip::kept_path(&dir, entry.id, entry.size.as_bytes()).exists());
    }

    /// Regression: a clip whose video left this PC before the app made its picture showed the
    /// poster for good. The upload makes it while the video is here, once: a current picture is not
    /// made again.
    #[test]
    fn the_upload_keeps_a_current_picture_beside_the_clip() {
        let (_dir, _paths, entry) = clip_on_disk("s3-picture-kept");
        let wall = WallTime::from_unix_millis(1);
        let clock = ManualClock::new(Timestamp::from_hns(1), wall);
        keep_picture(&clock, &entry, "the upload");
        let stored = picture::read_stored(&entry.video_path, Stamp::of(&entry));
        assert!(stored.is_some(), "made on the GPU's decoder, with the clip's stamp");
        let mut stale = entry.clone();
        stale.sidecar.duration = TimeSpan::from_secs(30);
        let made = std::cell::Cell::new(0);
        let still = |_: &Path, _: Moment| {
            made.set(made.get() + 1);
            Ok(RgbaImage { width: 16, height: 9, pixels: vec![90; 16 * 9 * 4] })
        };
        keep_picture_with(&clock, &entry, "the upload", still);
        assert_eq!(made.get(), 0, "a current picture is not made again");
        keep_picture_with(&clock, &stale, "the upload", still);
        assert_eq!(made.get(), 1, "a stale one is");
        assert!(picture::read_stored(&stale.video_path, Stamp::of(&stale)).is_some());
    }
}
