//! A job on its worker thread (`bsp-copy`): one clip's copy to the place, the files of a clip that
//! changed since (`crate::beside`), the sweep of what earlier runs left there
//! (`super::Desk::SWEEP`), or a test of the line's speed (`crate::uploads::measure`).
//!
//! **A clip** that goes to a bucket first gets its picture when it has none or a stale one
//! ([`keep_picture`]), while its video is here: nothing decodes a copy for a picture, and the card of
//! a clip only on its copy would show the poster for good. Then it goes through
//! `bsp_cloud::transfer` and its journal: the video in parts, the proof of what the place holds,
//! then a recording's layout, the picture, the input track and the sidecar. The copy goes into the
//! sidecar under this storage's id, the journal goes, then the copy of the video before, when there was
//! one (`crate::deletes`), and with "Remove" set the video leaves this PC
//! only once the place holds a checked copy that still matches it
//! (`bsp_cloud::transfer::release_copy`). A clip the app moves between two places
//! (`bsp_store::library::clip_move`) keeps its video: the move takes the one it fetched away
//! itself. So does one the user brought back to this PC, also while the copy was on its way
//! (`crate::library::leaves_after_upload`). A failure keeps the local file in every case.
//!
//! **Failures** sort by what the user can do ([`Failure`]): one that only the user
//! or the place can end (it refuses the sign-in, it is set up wrong, a service has no room) stops the
//! copies; one that passes by itself (unreachable, busy, a folder without room) and one of the clip alone
//! (its file changed or is gone, the copy did not match) skip the clip for a while; a stop leaves the
//! journal for the resume. An upload the place no longer knows (`Problem::Missing`) starts over soon: its
//! journal is gone.
//!
//! **The last word.** The worker always tells the control thread how its job ended, even when it
//! panics ([`LastWord`]), so the control thread never waits for a job that is gone.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use bsp_cloud::journal::{self, Journal};
use bsp_cloud::measure::{MeasureError, clear_leftovers};
use bsp_cloud::plan::SETTLE;
use bsp_cloud::settings::{AfterUpload, LineMeasurement};
use bsp_cloud::target::{ErrorClass, Problem, Target, TargetError};
use bsp_cloud::transfer::retry::CLIP_SKIP;
use bsp_cloud::transfer::{ClipUpload, TransferError, forget_expired_downloads, release_copy};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_decode::stills::{RgbaImage, StillError};
use bsp_i18n::{Kept, kept};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipCopy, ClipKind};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::{Moment, PICTURE_WIDTH, Stamp};
use bsp_store::library::{self, ClipEntry, CopyPatch, picture, strip};

use super::mailbox::{Mail, Post};
use super::{Files, Kind, Sweep, Words};
use crate::beside::{self, Sender, StaysInUse};
use crate::claims::Claims;
use crate::deletes::delete_left;
use crate::library::leaves_after_upload;
use crate::uploads::jobs::Seat;
use crate::uploads::line::Address;
use crate::uploads::measure::{self, Tools};

/// How long a clip whose file could not be read waits (our own).
const FILE_SKIP: TimeSpan = TimeSpan::from_secs(3600);

/// What a worker works with.
pub(super) struct Bench {
    pub(super) paths: AppPaths,
    pub(super) library: Arc<Catalogue>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) target: Arc<dyn Target>,
    pub(super) files: Files,
    /// Whose copies these are, and the id and the label they are recorded under.
    pub(super) addon: AddonId,
    pub(super) target_id: TargetId,
    pub(super) label: String,
    pub(super) after_upload: AfterUpload,
    /// The place stores the whole object's CRC64NVME.
    pub(super) checksum: bool,
    /// Whether a replaced file stays (`super::Desk::stays_in_use`).
    pub(super) stays_in_use: Arc<StaysInUse>,
    pub(super) words: Words,
    /// The clips somebody works at (`crate::claims`).
    pub(super) claims: Arc<Claims>,
    /// The job's place in the row of jobs: what they share, its stop and its progress.
    pub(super) seat: Seat,
}

/// A worker's job.
pub(super) enum Job {
    Sweep(Sweep),
    Clip(Box<ClipEntry>),
    /// Send what changed beside the video of a clip, which is or was at this path.
    Beside(ClipId, PathBuf),
    /// Test the line's speed to the place at this address.
    Measure(Address),
}

/// How a job ended.
pub(super) enum Outcome {
    /// The sweep removed this many unfinished copies, or why not.
    Swept(Result<u32, TargetError>),
    Clip {
        clip: ClipId,
        result: Result<Stored, Failure>,
    },
    Beside {
        clip: ClipId,
        result: Result<(), Failure>,
    },
    Measured(Result<LineMeasurement, MeasureError>),
    /// The worker ended without a word (module doc, The last word).
    Lost,
}

/// Tells the control thread how the job ended, once, also when the worker panics.
struct LastWord<M: Send + 'static> {
    job: u64,
    post: Post<M>,
    said: bool,
}

impl<M: Send + 'static> LastWord<M> {
    fn say(&mut self, outcome: Outcome) {
        self.said = true;
        self.post.send(Mail::Done { job: self.job, outcome });
    }
}

impl<M: Send + 'static> Drop for LastWord<M> {
    fn drop(&mut self) {
        if !self.said {
            self.post.send(Mail::Done { job: self.job, outcome: Outcome::Lost });
        }
    }
}

/// A clip at the place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stored {
    /// The copy was proven.
    pub(super) verified: bool,
    /// The video left this PC.
    pub(super) removed: bool,
}

/// Why a clip did not go (module doc, Failures).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Stopped,
    /// Only the user or the place ends it; the sentence for the user.
    Refused(Kept),
    Skipped {
        reason: Kept,
        retry_in: TimeSpan,
    },
}

/// Starts `job` on a worker thread of its own, in background processing mode.
pub(super) fn start<M: Send + 'static>(
    job: Job,
    bench: Bench,
    post: Post<M>,
) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name("bsp-copy".to_owned()).spawn(move || {
        let mut last = LastWord { job: bench.seat.job, post, said: false };
        // First: the first time it lowers the thread's priority too, which background mode does further.
        bench.seat.lanes.entered();
        if let Err(error) = crate::threads::begin_background_mode() {
            tracing::warn!("The copy thread reads at normal I/O priority: {error}");
        }
        last.say(run(job, &bench));
    })
}

/// Does `job` on this thread.
pub(super) fn run(job: Job, bench: &Bench) -> Outcome {
    match job {
        Job::Sweep(sweep) => {
            let journals = bench.files.journals_dir();
            forget_expired_downloads(&bench.files.downloads_dir(), bench.clock.wall_now());
            Outcome::Swept(sweep(bench.target.as_ref(), &journals, bench.clock.wall_now()))
        }
        Job::Clip(entry) => {
            let result = alone(bench, entry.id, || copy(bench, &entry));
            Outcome::Clip { clip: entry.id, result }
        }
        Job::Beside(clip, video) => {
            Outcome::Beside { clip, result: alone(bench, clip, || send_beside(bench, &video)) }
        }
        Job::Measure(address) => Outcome::Measured(measure(bench, &address)),
    }
}

/// Does `job` with `clip` for itself. A clip that somebody took since the plan was made is left to them:
/// the next plan shows what became of it.
fn alone<T>(
    bench: &Bench,
    clip: ClipId,
    job: impl FnOnce() -> Result<T, Failure>,
) -> Result<T, Failure> {
    let _ours = bench.claims.try_take(clip).ok_or(Failure::Stopped)?;
    job()
}

/// Tests the line's speed. The test holds space at the place while it runs, so one that a gate
/// stopped gives it back with a single call and not at the next test; a call that fails leaves it
/// to that one and to the sweep.
fn measure(bench: &Bench, address: &Address) -> Result<LineMeasurement, MeasureError> {
    let target = bench.target.as_ref();
    let (clock, seat) = (bench.clock.as_ref(), &bench.seat);
    let tools = Tools { target, address, clock, seat, one_part_each: true };
    let found = measure::run(&tools);
    if found == Err(MeasureError::Stopped)
        && let Err(error) = clear_leftovers(target)
    {
        tracing::info!("The stopped speed test holds its space until the next one: {error}");
    }
    found
}

/// Sends what changed beside `video` (`crate::beside`).
fn send_beside(bench: &Bench, video: &Path) -> Result<(), Failure> {
    let sender = Sender {
        library: &bench.library,
        addon: &bench.addon,
        target_id: &bench.target_id,
        target: bench.target.as_ref(),
        clock: bench.clock.as_ref(),
        seat: &bench.seat,
        checksum: bench.checksum,
        stays_in_use: bench.stays_in_use.as_ref(),
    };
    beside::send(&sender, video).map_err(|error| failure_of(&error, bench.words.kind()))
}

/// Copies `entry` to the place (module doc).
fn copy(bench: &Bench, entry: &ClipEntry) -> Result<Stored, Failure> {
    let pace = bench.seat.pace(bench.clock.as_ref());
    let transfer = bench.seat.transfer(bench.target.as_ref(), &pace);
    let journal = bench.files.journal_file(entry.id);
    if let Some(folder) = journal.parent()
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        return Err(file_failure(bench.words.no_journal(error.to_string())));
    }
    forget_journal_of(copy_of(bench, entry).as_ref(), &journal)
        .map_err(|error| file_failure(bench.words.no_journal(error.to_string())))?;
    if bench.words.kind().makes_pictures() {
        keep_picture((&bench.library, bench.clock.as_ref()), entry, "the upload");
    }
    let copy = transfer
        .upload_clip(&ClipUpload {
            clip: entry.id,
            target: &bench.target_id,
            video: &entry.video_path,
            recording: entry.sidecar.kind == ClipKind::Recording,
            journal: &journal,
            checksum: bench.checksum,
        })
        .map_err(|error| failure_of(&error, bench.words.kind()))?;
    let verified = copy.verified;
    // As the file is now: the copy may have changed while the video went.
    let before = library::read_entry(&entry.video_path).ok().and_then(|now| copy_of(bench, &now));
    let copy = copy.in_place_of(before);
    let of_us = |copy: &CloudCopy| copy.clone().into_copy_of(bench.addon.clone(), &bench.label);
    let was = of_us(&copy);
    let recorded = record(&bench.library, entry, was.clone())
        .map_err(|error| file_failure(kept!("work.no_sidecar", error = error.to_string())))?;
    if let Err(error) = journal::remove(&journal) {
        tracing::warn!("The journal of clip {} stays: {error}", entry.id);
    }
    if verified && !copy.left.is_empty() {
        let mut alone = copy.clone();
        let tidied = delete_left(bench.target.as_ref(), entry.id, &mut alone);
        let patch = CopyPatch::Renew { was, now: of_us(&alone) };
        if let Err(error) = tidied {
            // The copy goes on naming it, so the job for what changed tries again and tells the user.
            tracing::info!("The replaced copy of clip {} is not gone yet: {error}", entry.id);
        } else if let Err(error) =
            library::patch_copy(&bench.library, &entry.sidecar_path, entry.id, &patch)
        {
            tracing::warn!("Clip {} still names its replaced copy: {error}", entry.id);
        }
    }
    let removed = verified && release(bench, &recorded, &copy);
    Ok(Stored { verified, removed })
}

/// The copy of `entry` at this place that its sidecar records.
fn copy_of(bench: &Bench, entry: &ClipEntry) -> Option<CloudCopy> {
    CloudCopy::on_addon(&entry.sidecar, bench.addon.as_str(), &bench.target_id)
}

/// Removes the `journal` of an upload that ended with the copy `recorded`, which a program that died
/// right after the record leaves: its objects are the copy's, and the next upload would take them for
/// its own.
pub(crate) fn forget_journal_of(recorded: Option<&CloudCopy>, journal: &Path) -> io::Result<()> {
    let Some(recorded) = recorded else { return Ok(()) };
    let is_over = Journal::load(journal).is_some_and(|own| own.object == recorded.object);
    if is_over { journal::remove(journal) } else { Ok(()) }
}

/// Writes `copy` into the sidecar of `entry`; the entry as it is now.
fn record(library: &Catalogue, entry: &ClipEntry, copy: ClipCopy) -> io::Result<ClipEntry> {
    let patch = CopyPatch::Record(copy);
    library::patch_copy(library, &entry.sidecar_path, entry.id, &patch)?;
    library::read_entry(&entry.video_path)
}

/// Removes the video when the place is set to remove (module doc); whether it went.
fn release(bench: &Bench, entry: &ClipEntry, copy: &CloudCopy) -> bool {
    let still = |now: &ClipEntry| leaves_after_upload(&bench.paths, bench.after_upload, now);
    if !still(entry) {
        return false;
    }
    keep_strip(&bench.paths, entry);
    let why = "the copy is checked and the add-on is set to remove";
    match release_copy(
        (&bench.library, bench.target.as_ref()),
        copy,
        (AfterUpload::Remove, &still),
        entry,
        why,
    ) {
        Ok(()) => true,
        Err(kept) => {
            tracing::info!("The video of clip {} stays on this PC: {kept}", entry.id);
            false
        }
    }
}

/// Keeps the timeline strip of `entry` on this PC before its video leaves: the
/// app's player shows it for a clip that plays from its copy. The pictures are the
/// GPU's decoder's (`bsp_decode::stills`); a clip it refuses keeps no strip, and the move
/// goes on.
pub(super) fn keep_strip(paths: &AppPaths, entry: &ClipEntry) {
    keep_strip_with(paths, entry, |video| {
        bsp_decode::stills::filmstrip(video, strip::KEPT_CELLS, strip::KEPT_HEIGHT)
    });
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

/// Makes the picture of `entry` beside it on the GPU's decoder when it has none or a
/// stale one, for `by` (module doc, A clip); a failure of it is logged, never raised: the copy
/// and the move go on, and the card shows the poster.
pub(super) fn keep_picture(with: (&Catalogue, &dyn Clock), entry: &ClipEntry, by: &str) {
    keep_picture_with(with, entry, by, |video, moment| {
        bsp_decode::stills::thumbnail(video, moment.at, moment.earliest, PICTURE_WIDTH)
    });
}

/// [`keep_picture`] with the frame `still` makes of the video at a moment.
fn keep_picture_with(
    (library, clock): (&Catalogue, &dyn Clock),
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
        picture::write_picture(library, entry.id, &entry.video_path, &jpeg)
    });
    if let Err(error) = made {
        tracing::info!("No picture of clip {} is made: {error}", entry.id);
    }
}

/// The failure of a transfer error at a place of this `kind` (module doc, Failures).
pub(super) fn failure_of(error: &TransferError, kind: Kind) -> Failure {
    let is_refused = match error {
        TransferError::Stopped => return Failure::Stopped,
        TransferError::Target(error) | TransferError::Source(error) => {
            let has_room_later = error.is(Problem::Full) && !kind.tells_room();
            error.class() == ErrorClass::Refused && !has_room_later
        }
        _ => false,
    };
    if is_refused {
        return Failure::Refused(error.words().sentence());
    }
    let retry_in = match error {
        TransferError::FileChanged => SETTLE,
        TransferError::File { .. } => FILE_SKIP,
        TransferError::Target(error) | TransferError::Source(error)
            if error.class() == ErrorClass::Later
                || error.is(Problem::Missing)
                || error.is(Problem::Full) =>
        {
            SETTLE
        }
        TransferError::Target(_)
        | TransferError::Source(_)
        | TransferError::WrongCopy(_)
        | TransferError::OtherVideo(_)
        | TransferError::Stopped => CLIP_SKIP,
    };
    Failure::Skipped { reason: error.words().sentence(), retry_in }
}

const fn file_failure(reason: Kept) -> Failure {
    Failure::Skipped { reason, retry_in: FILE_SKIP }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bsp_cloud::Objects;
    use bsp_cloud::journal::Opening;
    use bsp_cloud::target::Proof;
    use bsp_cloud::verify::FileStamp;
    use bsp_media::test_support::{TempDir, write_clip};
    use bsp_model::clip::Sidecar;
    use bsp_model::time::{ManualClock, Timestamp, WallTime};
    use bsp_model::units::ByteSize;

    use super::*;

    fn target(problem: Problem) -> TransferError {
        TransferError::Target(TargetError::new(problem, "the place said no"))
    }

    /// A clip of the fixture on a temp disk: its entry and the folders around it.
    fn clip_on_disk(name: &str) -> (TempDir, Arc<Catalogue>, ClipEntry) {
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
        let library = Catalogue::of(&paths);
        library::write_new(&library, &sidecar, &video).unwrap();
        let entry = library::read_entry(&video).unwrap();
        (dir, library, entry)
    }

    /// The strip of a clip is made by the GPU's decoder; the pattern backend stands in for it.
    #[test]
    fn the_kept_strip_is_made_by_the_gpu_decoder() {
        let (_dir, library, entry) = clip_on_disk("copies-strip-kept");
        let paths = library.paths();
        keep_strip(&paths, &entry);
        let dir = paths.kept_strips_dir().unwrap();
        assert!(strip::kept_path(&dir, entry.id, entry.size.as_bytes()).exists());
    }

    /// Regression: a program that died between the record of a copy and the end of its journal left
    /// the journal. The next video of the clip took what the journal names for an upload that was given
    /// up and deleted it, the copy that is on file. A journal of any other object goes on.
    #[test]
    fn the_journal_of_a_recorded_copy_is_over() {
        let dir = TempDir::new("copies-journal");
        let file = dir.join("journal.json");
        let target = TargetId::new("main").unwrap();
        let (started, size) = (WallTime::from_unix_millis(1), ByteSize::from_bytes(5));
        let write = |object: &str| {
            let journal = Journal::open(Opening {
                clip: ClipId::from_u128(1),
                target: target.clone(),
                place: None,
                name: "Test/clip.mp4".to_owned(),
                object: object.to_owned(),
                is_once: false,
                upload_id: None,
                part_size: 5,
                file: FileStamp { size, modified: started },
                like: None,
                started,
                checksum: true,
                proof: Proof::Ahead,
            });
            journal.save(&file).unwrap();
        };
        let copy = CloudCopy {
            target: target.clone(),
            object: "Test/clip.mp4".to_owned(),
            beside: BTreeMap::new(),
            sent: BTreeMap::new(),
            objects: Objects::default(),
            size,
            file_modified: started,
            etag: String::new(),
            crc64nvme: None,
            uploaded: started,
            verified: true,
            left: Vec::new(),
        };
        for (object, recorded, stays) in [
            ("Test/clip.mp4", Some(&copy), false),
            ("Test/clip (2).mp4", Some(&copy), true),
            ("Test/clip.mp4", None, true),
        ] {
            write(object);
            forget_journal_of(recorded, &file).unwrap();
            assert_eq!(file.exists(), stays, "{object}");
        }
    }

    /// A refused sign-in and a service without room stop the copies; a place that is away or busy, a folder
    /// without room, which nobody tells of, and an upload the place no longer knows wait and go again; a stop
    /// leaves the journal.
    #[test]
    fn a_failure_stops_the_moves_skips_the_clip_or_leaves_it_for_the_resume() {
        let folder = Kind::Folder;
        assert_eq!(failure_of(&TransferError::Stopped, folder), Failure::Stopped);
        for (problem, kind) in [(Problem::KeysRefused, folder), (Problem::Full, Kind::Service)] {
            assert_eq!(
                failure_of(&target(problem), kind),
                Failure::Refused(Kept::from("the place said no").sentence())
            );
        }
        for later in [Problem::Unreachable, Problem::Busy, Problem::Missing, Problem::Full] {
            let Failure::Skipped { retry_in, .. } = failure_of(&target(later), folder) else {
                panic!("{later:?} skips the clip")
            };
            assert_eq!(retry_in, SETTLE, "{later:?}");
        }
        let Failure::Skipped { retry_in, .. } = failure_of(&target(Problem::Rejected), folder)
        else {
            panic!("a clip the place will not take is skipped")
        };
        assert_eq!(retry_in, CLIP_SKIP);
    }

    /// Regression: a clip whose video left this PC before the app made its picture showed the
    /// poster for good. The upload makes it while the video is here, once: a current picture is not
    /// made again.
    #[test]
    fn the_upload_keeps_a_current_picture_beside_the_clip() {
        let (_dir, library, entry) = clip_on_disk("copies-picture-kept");
        let wall = WallTime::from_unix_millis(1);
        let clock = ManualClock::new(Timestamp::from_hns(1), wall);
        keep_picture((&library, &clock), &entry, "the upload");
        let stored = picture::read_stored(&entry.video_path, Stamp::of(&entry));
        assert!(stored.is_some(), "made on the GPU's decoder, with the clip's stamp");
        let longer = |sidecar: &mut Sidecar| sidecar.duration = TimeSpan::from_secs(30);
        let made = std::cell::Cell::new(0);
        let still = |_: &Path, _: Moment| {
            made.set(made.get() + 1);
            Ok(RgbaImage { width: 16, height: 9, pixels: vec![90; 16 * 9 * 4] })
        };
        keep_picture_with((&library, &clock), &entry, "the upload", still);
        assert_eq!(made.get(), 0, "a current picture is not made again");
        let stale = library::update_sidecar(&library, &entry, longer).unwrap();
        keep_picture_with((&library, &clock), &stale, "the upload", still);
        assert_eq!(made.get(), 1, "a stale one is");
        assert!(picture::read_stored(&stale.video_path, Stamp::of(&stale)).is_some());
    }
}
