//! A job on its worker thread (`bsp-share`): one clip's copy to the share, or the sweep of the
//! temp files of copies no journal names any more.
//!
//! **A clip** goes as the S3 add-on's does (`addon_cloud_s3`'s `upload::work`), through
//! `bsp_cloud::transfer` and its journal: the video in parts into a temp file on the share, the
//! proof by reading it back, the rename, then the picture, the sidecar and a
//! recording's layout. The copy goes into the sidecar under this add-on's id, the journal goes,
//! and with "Remove" set the video leaves this PC only once the share holds a checked copy that
//! still matches it (`bsp_cloud::transfer::release_copy`). A failure keeps the local file in
//! every case.
//!
//! **Failures** sort by what the user can do ([`Failure`]): one that only a new test can end
//! (the share refuses the sign-in, the folder is set up wrong) stops the moves; one that passes
//! by itself (unreachable, busy, the share full) and one of the clip alone (its file changed or
//! is gone, the copy did not match) skip the clip for a while; a stop leaves the journal for the
//! resume.
//!
//! **The last word.** The worker always tells the control thread how its job ended, even when it
//! panics ([`LastWord`]), so the control thread never waits for a job that is gone.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;

use bsp_cloud::journal;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::plan::SETTLE;
use bsp_cloud::settings::AfterUpload;
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::target::{ErrorClass, TargetError};
use bsp_cloud::transfer::retry::CLIP_SKIP;
use bsp_cloud::transfer::{ClipUpload, Transfer, TransferError, release_copy, sweep_leftovers};
use bsp_cloud::wait::StopSignal;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_decode::stills::{RgbaImage, StillError};
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan};
use bsp_store::AppPaths;
use bsp_store::library::{self, ClipEntry, CopyPatch, picture, strip};

use crate::mailbox::{Mail, Post};
use crate::settings::{self, SharePlace, place_id, share_id};

/// How long a clip whose file could not be read waits (the S3 add-on's number).
pub(crate) const FILE_SKIP: TimeSpan = TimeSpan::from_secs(3600);

/// What a worker works with.
pub(crate) struct Bench {
    pub(crate) job: u64,
    pub(crate) paths: AppPaths,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) target: Arc<ShareTarget>,
    pub(crate) place: SharePlace,
    pub(crate) stop: Arc<StopSignal>,
    pub(crate) progress: Arc<Progress>,
}

/// A worker's job.
pub(crate) enum Job {
    Sweep,
    Clip(Box<ClipEntry>),
}

/// How a job ended.
pub(crate) enum Outcome {
    /// The sweep removed this many temp files, or why not.
    Swept(Result<u32, TargetError>),
    Clip {
        clip: ClipId,
        result: Result<Stored, Failure>,
    },
    /// The worker ended without a word (module doc, The last word).
    Lost,
}

/// Tells the control thread how the job ended, once, also when the worker panics.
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

/// A clip on the share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stored {
    /// The copy was proven by reading it back.
    pub(crate) verified: bool,
    /// The video left this PC.
    pub(crate) removed: bool,
}

/// Why a clip did not go (module doc, Failures).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Stopped,
    /// Only a new test ends it; the sentence for the user.
    Refused(String),
    Skipped {
        reason: String,
        retry_in: TimeSpan,
    },
}

/// Starts `job` on a worker thread of its own, in background processing mode.
pub(crate) fn start(job: Job, bench: Bench, post: Post) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name("bsp-share".to_owned()).spawn(move || {
        let mut last = LastWord { job: bench.job, post, said: false };
        if let Err(error) = bsp_addon_kit::threads::begin_background_mode() {
            tracing::warn!("The copy thread reads at normal I/O priority: {error}");
        }
        let outcome = match job {
            Job::Sweep => Outcome::Swept(sweep(&bench)),
            Job::Clip(entry) => Outcome::Clip { clip: entry.id, result: copy(&bench, &entry) },
        };
        last.say(outcome);
    })
}

/// Removes the temp files of copies no young journal names (`bsp_cloud::transfer::leftovers`).
fn sweep(bench: &Bench) -> Result<u32, TargetError> {
    let journals = settings::journals_dir(&bench.paths);
    sweep_leftovers(bench.target.as_ref(), &journals, bench.clock.wall_now())
}

/// Copies `entry` to the share (module doc).
fn copy(bench: &Bench, entry: &ClipEntry) -> Result<Stored, Failure> {
    let pace = Pace::free(bench.clock.as_ref(), bench.stop.as_ref());
    let transfer = Transfer::new(bench.target.as_ref(), &pace, &bench.progress);
    let journal = settings::journal_file(&bench.paths, entry.id);
    if let Some(folder) = journal.parent()
        && let Err(error) = std::fs::create_dir_all(folder)
    {
        return Err(file_failure("The copy's journal folder could not be made", &error));
    }
    let picture = picture::picture_path(&entry.video_path);
    let target: TargetId = place_id();
    let copy = transfer
        .upload_clip(&ClipUpload {
            clip: entry.id,
            target: &target,
            video: &entry.video_path,
            picture: picture.is_file().then_some(picture.as_path()),
            sidecar: &entry.sidecar_path,
            recording: entry.sidecar.kind == ClipKind::Recording,
            journal: &journal,
            checksum: true,
        })
        .map_err(|error| failure_of(&error))?;
    let verified = copy.verified;
    let label = bench.place.label();
    let recorded = record(entry, copy.clone(), &label)
        .map_err(|error| file_failure("The copy could not be written into the sidecar", &error))?;
    if let Err(error) = journal::remove(&journal) {
        tracing::warn!("The journal of clip {} stays: {error}", entry.id);
    }
    let removed = verified && release(bench, &recorded, &copy);
    Ok(Stored { verified, removed })
}

/// Writes `copy` into the sidecar of `entry` under this add-on's id; the entry as it is now.
fn record(entry: &ClipEntry, copy: CloudCopy, label: &str) -> io::Result<ClipEntry> {
    let patch = CopyPatch::Record(copy.into_copy_of(share_id(), label));
    library::patch_copy(&entry.sidecar_path, entry.id, &patch)?;
    library::read_entry(&entry.video_path)
}

/// Removes the video when the place is set to remove (module doc); whether it went.
fn release(bench: &Bench, entry: &ClipEntry, copy: &CloudCopy) -> bool {
    if bench.place.after_upload != AfterUpload::Remove {
        return false;
    }
    keep_strip(&bench.paths, entry);
    let why = "the copy is checked and the share is set to remove";
    match release_copy(bench.target.as_ref(), copy, AfterUpload::Remove, entry, why) {
        Ok(()) => true,
        Err(kept) => {
            tracing::info!("The video of clip {} stays on this PC: {kept}", entry.id);
            false
        }
    }
}

/// Keeps the timeline strip of `entry` on this PC before its video leaves, as the S3 add-on
/// does: the app's player shows it for a clip that plays from its copy. The pictures are the
/// GPU's decoder's (`bsp_decode::stills`); a clip it refuses keeps no strip, and the move
/// goes on.
pub(crate) fn keep_strip(paths: &AppPaths, entry: &ClipEntry) {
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

/// The failure of a transfer error (module doc, Failures).
pub(crate) fn failure_of(error: &TransferError) -> Failure {
    let class = match error {
        TransferError::Stopped => return Failure::Stopped,
        TransferError::Target(error) => Some(error.class()),
        _ => None,
    };
    if class == Some(ErrorClass::Refused) {
        return Failure::Refused(sentence(&error.to_string()));
    }
    let retry_in = match error {
        TransferError::FileChanged => SETTLE,
        TransferError::File { .. } => FILE_SKIP,
        TransferError::Target(error) if error.class() == ErrorClass::Later => SETTLE,
        TransferError::Target(_) | TransferError::WrongCopy(_) | TransferError::Stopped => {
            CLIP_SKIP
        }
    };
    Failure::Skipped { reason: sentence(&error.to_string()), retry_in }
}

fn file_failure(what: &str, error: &io::Error) -> Failure {
    Failure::Skipped { reason: format!("{what}: {error}."), retry_in: FILE_SKIP }
}

/// `text` as a sentence: a capital first, a full stop last.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut sentence: String = first.to_uppercase().chain(chars).collect();
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

#[cfg(test)]
mod tests {
    use bsp_cloud::target::Problem;
    use bsp_decode::{DecodeError, Refusal};
    use bsp_media::test_support::{TempDir, write_clip};
    use bsp_model::clip::{Sidecar, VideoCodec};

    use super::*;

    fn target(problem: Problem) -> TransferError {
        TransferError::Target(TargetError::new(problem, "the share said no"))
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
        sidecar.id = ClipId::from_u128(7);
        library::write_new(&sidecar, &video).unwrap();
        let entry = library::read_entry(&video).unwrap();
        (dir, paths, entry)
    }

    /// The strip of a clip is made by the GPU's decoder; the pattern backend stands in for it.
    #[test]
    fn the_kept_strip_is_made_by_the_gpu_decoder() {
        let (_dir, paths, entry) = clip_on_disk("share-strip-kept");
        keep_strip(&paths, &entry);
        let dir = paths.kept_strips_dir().unwrap();
        assert!(strip::kept_path(&dir, entry.id, entry.size.as_bytes()).exists());
    }

    /// A clip the GPU refuses keeps no strip, and nothing fails: the move goes on.
    #[test]
    fn a_clip_the_gpu_refuses_keeps_no_strip() {
        let (_dir, paths, entry) = clip_on_disk("share-strip-refused");
        let refusal = DecodeError::Refused {
            codec: VideoCodec::Hevc,
            full_chroma: true,
            bit_depth: 8,
            why: Refusal::FullChroma,
        };
        keep_strip_with(&paths, &entry, |_| Err(StillError::Decode(refusal)));
        let dir = paths.kept_strips_dir().unwrap();
        assert!(!strip::kept_path(&dir, entry.id, entry.size.as_bytes()).exists());
    }

    /// The user's actionable failures: a refused sign-in stops the moves
    /// until a new test; an unreachable or full share and a missing folder wait and go again; a
    /// stop leaves the journal.
    #[test]
    fn a_failure_stops_the_moves_skips_the_clip_or_leaves_it_for_the_resume() {
        assert_eq!(failure_of(&TransferError::Stopped), Failure::Stopped);
        assert_eq!(
            failure_of(&target(Problem::KeysRefused)),
            Failure::Refused("The share said no.".to_owned())
        );
        for later in [Problem::Unreachable, Problem::Busy] {
            let Failure::Skipped { retry_in, .. } = failure_of(&target(later)) else {
                panic!("{later:?} skips the clip")
            };
            assert_eq!(retry_in, SETTLE, "{later:?}");
        }
        let Failure::Skipped { retry_in, .. } = failure_of(&target(Problem::Rejected)) else {
            panic!("a clip the share will not take is skipped")
        };
        assert_eq!(retry_in, CLIP_SKIP);
    }
}
