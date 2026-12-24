//! The editor's work off the UI thread, on the app's background workers (below normal
//! priority, `ui_base::runtime::Background`):
//!
//! - **Facts**: `bsp_media::probe` counts the clip's presented frames, so the out point can stand
//!   on the last frame exactly (the player's duration is the longest track's).
//! - **Strips**: [`crate::strips`].
//! - **First frames**: [`crate::firsts`], the neighbours' first keyframes.
//! - **The trimmed save**: `bsp_media::trim` into the new file beside the source, under the first
//!   name whose video and sidecar are both free, then its sidecar through
//!   `bsp_store::library::write_new` (RS-PERF-07) and its picture (`bsp_store::library::picture`).
//!   A clip with input data gets the cut of its track beside the new video first
//!   (`crate::input::cut_beside`), and the sidecar carries the overlay's look; a track that cannot
//!   be cut fails the save and leaves no file. It is kept: an app that exits right after waits up
//!   to `EXIT_WAIT` for it; a cut-off trim leaves no file, the writer is atomic.
//! - **The parts of a split**: each a trimmed save, all from one opening of the recording
//!   (`bsp_media::Trimmer`), since opening one walks every fragment.
//! - **Writes to a clip's own files** ([`Writes`]): rename, the favourite, the tags, labels, its
//!   own input overlay, the removal of its input data, the cut of its video and the delete. They
//!   run one at a time in the order the user made them, each on the entry the previous one left (a
//!   rename moves the files the next write touches), so no write undoes another (UW-05).
//! - **The cut** ("Trim this clip"): `bsp_media::trim` writes the kept part into a temp file beside
//!   the clip's video, [`check_cut`] reads it back, and `bsp_store::library::replace_video` puts it
//!   in the video's place and rewrites the sidecar, all of it or nothing; then the picture is made
//!   again. The cut of the clip's input track is written beside the temp file before the swap,
//!   which takes it along. A failure before the swap removes the temp file and leaves the clip as
//!   it was.
//!
//! - **The export with the overlay** ([`export`]; `crate::overlay_export`): the app's
//!   exporter writes the new video under the first free name, then the sidecar and the picture
//!   follow as for a trimmed save. It takes minutes, not milliseconds, so it has a thread of its
//!   own (`ui-export`) and never holds one of the two workers; it is not kept: an app that exits
//!   ends the export, which leaves no file.
//!
//! Every write next to a clip, the saves among them, goes through the app's [`ClipFiles`]:
//! [`DiskFiles`] in the app and the walkthroughs (with its exporter; a delete deletes for good), a
//! refusal in a shot start (`bsp-app` `shot`).
//!
//! Every job sends its result on the editor's channel before it ends; the worker's end wakes the UI
//! once (UR-05). The channel is unbounded: one message per job, and jobs come from the user's own
//! actions and the clips on screen.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use bsp_media::MediaError;
use bsp_model::clip::{InputOverlay, Label, Sidecar};
use bsp_model::ids::ClipId;
use bsp_store::library::picture::{self, Moment, PICTURE_WIDTH, Stamp};
use bsp_store::library::{self, ClipEntry, DeleteOutcome, Trigger};
use ui_base::runtime::Spawner;

use crate::firsts::FirstKey;
use crate::input;
use crate::logic::export::{CutPlan, ExportPlan, OverlayExportPlan};
use crate::overlay_export::{ExportFailure, ExportWatch, Exporter, OverlayExport};
use crate::strips::{StripImage, StripKey};

/// Every write the editor makes next to a clip (module doc). Called on a worker, one at a time;
/// each returns the entry as the disk holds it afterwards.
pub trait ClipFiles: Send + Sync {
    /// Changes the sidecar of `entry` (`bsp_store::library::update_sidecar`).
    fn update_sidecar(
        &self,
        entry: &ClipEntry,
        change: &mut dyn FnMut(&mut Sidecar),
    ) -> io::Result<ClipEntry>;
    fn rename(&self, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry>;
    /// Deletes the clips' files for good (`bsp_store::library::delete_clips`).
    fn delete(&self, entries: &[ClipEntry], trigger: Trigger<'_>) -> io::Result<DeleteOutcome>;
    /// Writes the trimmed clip of `plan` from `source` beside it, with its sidecar and picture; the
    /// user's sentence when it fails (UW-03).
    fn save_trimmed(&self, plan: ExportPlan, source: &Path) -> Result<ClipEntry, String>;
    /// Writes the clip of each plan from `source` beside it as [`ClipFiles::save_trimmed`] does,
    /// from one opening of the source, every sound track kept: a long recording's split. `made`
    /// hears each clip once it is written; the user's sentence when one fails, the clips before it
    /// kept.
    fn save_parts(
        &self,
        plans: Vec<ExportPlan>,
        source: &Path,
        made: &mut dyn FnMut(ClipEntry),
    ) -> Result<(), String>;
    /// Cuts the video of `entry` down to the kept part of `plan` and rewrites its sidecar and
    /// picture (module doc, The cut); the user's sentence when it fails, the clip then as it was
    /// (UW-03).
    fn cut(&self, entry: &ClipEntry, plan: &CutPlan) -> Result<ClipEntry, String>;
    /// "Remove input data": deletes the companion file of `entry` and takes the clip's own
    /// overlay out of its sidecar; the clip's video stays.
    fn remove_input(&self, entry: &ClipEntry) -> io::Result<ClipEntry>;
    /// "Save with overlay": writes the clip of `plan` from `source` beside it, the overlay burnt
    /// into its picture, with its sidecar and picture (module doc). It returns when the export has
    /// ended; `watch` hears how far it is and carries the user's Cancel.
    fn export_overlay(
        &self,
        plan: OverlayExportPlan,
        source: &Path,
        watch: &ExportWatch,
    ) -> Result<ClipEntry, ExportFailure>;
}

/// The editor's writes on the disk, with `export` for the export with the overlay (module doc).
pub struct DiskFiles {
    pub export: Exporter,
}

impl ClipFiles for DiskFiles {
    fn update_sidecar(
        &self,
        entry: &ClipEntry,
        change: &mut dyn FnMut(&mut Sidecar),
    ) -> io::Result<ClipEntry> {
        library::update_sidecar(entry, change)
    }

    fn rename(&self, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry> {
        library::rename(entry, title)
    }

    fn delete(&self, entries: &[ClipEntry], trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        Ok(library::delete_clips(entries, trigger))
    }

    fn save_trimmed(&self, plan: ExportPlan, source: &Path) -> Result<ClipEntry, String> {
        let trimmer = bsp_media::Trimmer::open(source).map_err(|error| save_sentence(&error))?;
        run_save(&trimmer, plan, source)
    }

    fn save_parts(
        &self,
        plans: Vec<ExportPlan>,
        source: &Path,
        made: &mut dyn FnMut(ClipEntry),
    ) -> Result<(), String> {
        let trimmer = bsp_media::Trimmer::open(source).map_err(|error| save_sentence(&error))?;
        for mut plan in plans {
            plan.keep_audio = vec![true; trimmer.audio_tracks()];
            made(run_save(&trimmer, plan, source)?);
        }
        Ok(())
    }

    fn cut(&self, entry: &ClipEntry, plan: &CutPlan) -> Result<ClipEntry, String> {
        run_cut(entry, plan)
    }

    fn remove_input(&self, entry: &ClipEntry) -> io::Result<ClipEntry> {
        match std::fs::remove_file(library::input::input_path(&entry.video_path)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            Ok(()) | Err(_) => {}
        }
        self.update_sidecar(entry, &mut |sidecar| sidecar.overlay = None)
    }

    fn export_overlay(
        &self,
        plan: OverlayExportPlan,
        source: &Path,
        watch: &ExportWatch,
    ) -> Result<ClipEntry, ExportFailure> {
        let destination = plan.output_path(Path::exists).ok_or(ExportFailure::NoName)?;
        let job = OverlayExport {
            source: source.to_path_buf(),
            destination: destination.clone(),
            overlay: plan.overlay,
        };
        let exported = (self.export)(&job, watch);
        watch.ended();
        let mut sidecar = plan.sidecar;
        sidecar.duration = exported?.duration;
        let entry = library::write_new(&sidecar, &destination).map_err(|error| {
            tracing::warn!(%error, "editor: the exported clip's sidecar was not written");
            ExportFailure::Details
        })?;
        save_picture(&entry);
        Ok(entry)
    }
}

/// A finished job.
pub enum Done {
    Facts {
        id: ClipId,
        frames: Option<usize>,
    },
    Strip {
        key: StripKey,
        result: Result<StripImage, String>,
    },
    First {
        key: FirstKey,
        result: Result<bsp_media::RgbaImage, String>,
    },
    Saved {
        source: ClipId,
        result: Result<Box<ClipEntry>, String>,
    },
    Wrote {
        id: ClipId,
        op: OpKind,
        result: Result<Written, String>,
    },
    /// "Save with overlay" of the clip `source` ended.
    Exported {
        source: ClipId,
        result: Result<Box<ClipEntry>, ExportFailure>,
    },
    /// The open clip's input track: opened, or a span of it read (`crate::input`).
    Input {
        id: ClipId,
        arrived: input::Arrived,
    },
}

/// What a write to a clip's own files does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Rename(String),
    /// Into the favourites, or out of them.
    Favourite(bool),
    /// "Trim this clip": the clip's video cut down to the kept part.
    Cut(CutPlan),
    /// The user's tags, in their one spelling (`bsp_model::clip::tags`).
    Tags(Vec<String>),
    Label(Label),
    /// Deleted for good, after the label, if any.
    Delete(Option<Label>),
    /// The clip's own input overlay; `None` takes it away, and the clip follows its game's again.
    Overlay(Option<Box<InputOverlay>>),
    /// "Remove input data": the clip's companion file goes, and its own overlay with it.
    RemoveInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Rename,
    Favourite,
    Cut,
    Tags,
    Label,
    Delete,
    Overlay,
    RemoveInput,
}

impl Op {
    fn kind(&self) -> OpKind {
        match self {
            Self::Rename(_) => OpKind::Rename,
            Self::Favourite(_) => OpKind::Favourite,
            Self::Cut(_) => OpKind::Cut,
            Self::Tags(_) => OpKind::Tags,
            Self::Label(_) => OpKind::Label,
            Self::Delete(_) => OpKind::Delete,
            Self::Overlay(_) => OpKind::Overlay,
            Self::RemoveInput => OpKind::RemoveInput,
        }
    }
}

pub enum Written {
    Entry(Box<ClipEntry>),
    Deleted(DeleteOutcome),
}

/// The writes to clips' own files, one at a time (module doc).
pub struct Writes {
    files: Arc<dyn ClipFiles>,
    queue: VecDeque<(ClipId, Op)>,
    is_busy: bool,
    /// The newest entry of each clip with writes queued or running.
    latest: HashMap<ClipId, ClipEntry>,
}

impl Writes {
    /// No writes yet; each goes through `files`.
    pub fn new(files: Arc<dyn ClipFiles>) -> Self {
        Self { files, queue: VecDeque::new(), is_busy: false, latest: HashMap::new() }
    }

    /// Queues `op` on the clip of `entry`.
    pub fn push(&mut self, entry: &ClipEntry, op: Op, jobs: (&Spawner, &Sender<Done>)) {
        self.latest.entry(entry.id).or_insert_with(|| entry.clone());
        self.queue.push_back((entry.id, op));
        self.next(jobs);
    }

    /// A later edit already contains all tags from the one that just finished.
    pub fn tags_queued(&self, id: ClipId) -> bool {
        self.queue.iter().any(|(clip, op)| *clip == id && matches!(op, Op::Tags(_)))
    }

    /// Takes the result of the running write: the newest entry of its clip is the one it left.
    pub fn finished(
        &mut self,
        id: ClipId,
        result: &Result<Written, String>,
        jobs: (&Spawner, &Sender<Done>),
    ) {
        self.is_busy = false;
        match result {
            Ok(Written::Entry(entry)) => {
                self.latest.insert(id, ClipEntry::clone(entry));
            }
            Ok(Written::Deleted(_)) | Err(_) => {
                // A failed write leaves the next ones of this clip without a known state.
                self.queue.retain(|(queued, _)| *queued != id);
            }
        }
        if !self.queue.iter().any(|(queued, _)| *queued == id) {
            self.latest.remove(&id);
        }
        self.next(jobs);
    }

    pub fn is_busy(&self) -> bool {
        self.is_busy || !self.queue.is_empty()
    }

    fn next(&mut self, (spawner, done): (&Spawner, &Sender<Done>)) {
        if self.is_busy {
            return;
        }
        let Some((id, op)) = self.queue.pop_front() else { return };
        let Some(entry) = self.latest.get(&id).cloned() else { return };
        self.is_busy = true;
        let (done, files) = (done.clone(), Arc::clone(&self.files));
        spawner.spawn_kept(move || {
            let kind = op.kind();
            let result = write(&entry, op, files.as_ref());
            // The editor is gone when nobody listens; the write is on disk either way.
            let _editor_gone = done.send(Done::Wrote { id, op: kind, result });
        });
    }
}

fn write(entry: &ClipEntry, op: Op, files: &dyn ClipFiles) -> Result<Written, String> {
    let labelled = |entry: &ClipEntry, label: Option<Label>| match label {
        Some(label) => {
            files.update_sidecar(entry, &mut |sidecar| sidecar.labels.push(label.clone()))
        }
        None => Ok(entry.clone()),
    };
    let written = |entry: ClipEntry| Written::Entry(Box::new(entry));
    let result = match op {
        Op::Rename(title) => files.rename(entry, &title).map(written),
        Op::Favourite(is_favourite) => files
            .update_sidecar(entry, &mut |sidecar| sidecar.favourite = is_favourite)
            .map(written),
        // The cut words its own failures: they come from the trim, the check or the swap.
        Op::Cut(plan) => return files.cut(entry, &plan).map(written),
        Op::Tags(tags) => {
            files.update_sidecar(entry, &mut |sidecar| sidecar.tags.clone_from(&tags)).map(written)
        }
        Op::Label(label) => labelled(entry, Some(label)).map(written),
        Op::Overlay(overlay) => files
            .update_sidecar(entry, &mut |sidecar| {
                sidecar.overlay = overlay.as_deref().cloned();
            })
            .map(written),
        Op::RemoveInput => files.remove_input(entry).map(written),
        Op::Delete(label) => labelled(entry, label)
            .and_then(|entry| files.delete(std::slice::from_ref(&entry), Trigger::Owner))
            .map(Written::Deleted),
    };
    result.map_err(|error| write_sentence(&error))
}

/// The plain reason a write to a clip's files failed (UW-03).
fn write_sentence(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::AlreadyExists => "Another clip in this folder already has that name.".to_owned(),
        io::ErrorKind::InvalidInput => "That name has no characters a file name can use.".to_owned(),
        io::ErrorKind::NotFound => "The clip's files are gone from their folder.".to_owned(),
        io::ErrorKind::PermissionDenied => {
            "Windows did not let Backspin change the clip's files. Another program may have them open.".to_owned()
        }
        // Another part of the app needs the clip as it is, and says why.
        io::ErrorKind::ResourceBusy if error.get_ref().is_some() => error.to_string(),
        _ => "Backspin could not change the clip's files. Check the drive and try again.".to_owned(),
    }
}

/// Counts the clip's presented frames.
pub fn facts(id: ClipId, path: &Path, (spawner, done): (&Spawner, &Sender<Done>)) {
    let (path, done) = (path.to_path_buf(), done.clone());
    spawner.spawn(move || {
        let frames =
            bsp_media::probe(&path).ok().map(|probe| probe.frames).filter(|frames| *frames > 0);
        // The editor is gone when nobody listens.
        let _editor_gone = done.send(Done::Facts { id, frames });
    });
}

/// Writes the trimmed clip of `plan` from `source` and its sidecar through `files`.
pub fn save(
    (source_id, source): (ClipId, &Path),
    plan: ExportPlan,
    files: &Arc<dyn ClipFiles>,
    (spawner, done): (&Spawner, &Sender<Done>),
) {
    let (source, done, files) = (source.to_path_buf(), done.clone(), Arc::clone(files));
    spawner.spawn_kept(move || {
        let result = files.save_trimmed(plan, &source).map(Box::new);
        // The editor is gone when nobody listens; the new clip is on disk and the next scan
        // finds it.
        let _editor_gone = done.send(Done::Saved { source: source_id, result });
    });
}

/// Runs the export of `plan` from `source` through `files` on a thread of its own (module doc);
/// `wake` repaints the page when it has ended.
pub fn export(
    (source_id, source): (ClipId, &Path),
    plan: OverlayExportPlan,
    (files, watch): (&Arc<dyn ClipFiles>, &Arc<ExportWatch>),
    (wake, done): (egui::Context, &Sender<Done>),
) {
    let (source, files, watch) = (source.to_path_buf(), Arc::clone(files), Arc::clone(watch));
    let (ended, failed) = (done.clone(), done.clone());
    let work = move || {
        ui_base::platform::lower_thread_priority();
        let result = files.export_overlay(plan, &source, &watch).map(Box::new);
        // The editor is gone when nobody listens; the new clip is on disk and the next scan
        // finds it.
        let _editor_gone = ended.send(Done::Exported { source: source_id, result });
        wake.request_repaint();
    };
    if let Err(error) = std::thread::Builder::new().name("ui-export".to_owned()).spawn(work) {
        tracing::warn!(%error, "editor: no thread for the export");
        let result = Err(ExportFailure::Other);
        let _editor_gone = failed.send(Done::Exported { source: source_id, result });
    }
}

/// [`DiskFiles::save_trimmed`]: a name is free only while its video and its sidecar are both
/// absent, since `write_new` never replaces a sidecar (`ExportPlan::output_path`).
fn run_save(
    trimmer: &bsp_media::Trimmer,
    plan: ExportPlan,
    source: &Path,
) -> Result<ClipEntry, String> {
    let dst = plan.output_path(Path::exists).ok_or_else(|| {
        "Every name for the trimmed clip is taken in its folder. Rename or move some clips and try again.".to_owned()
    })?;
    let report = trimmer
        .cut(&dst, plan.in_at, plan.out_at, &plan.keep_audio)
        .map_err(|error| save_sentence(&error))?;
    if let Err(error) = input::cut_beside(source, &dst, plan.in_at, report.duration) {
        remove_temp(&dst);
        return Err(input::cut_sentence(&error));
    }
    let mut sidecar = plan.sidecar;
    sidecar.duration = report.duration;
    let entry = library::write_new(&sidecar, &dst).map_err(|error| {
        tracing::warn!(%error, "editor: the trimmed clip's sidecar was not written");
        "The trimmed clip was written, but its details were not. Check the drive and try again."
            .to_owned()
    })?;
    save_picture(&entry);
    Ok(entry)
}

/// [`DiskFiles::cut`] (module doc, The cut).
fn run_cut(entry: &ClipEntry, plan: &CutPlan) -> Result<ClipEntry, String> {
    let source = entry.video_path.as_path();
    let kept = bsp_store::atomic::temp_path(source).map_err(|error| cut_sentence(&error))?;
    let cut = bsp_media::trim(source, &kept, plan.in_at, plan.out_at, &plan.keep_audio)
        .map_err(|error| save_sentence(&error))
        .and_then(|report| check_cut(&kept, &report).map(|()| report))
        .and_then(|report| {
            input::cut_beside(source, &kept, plan.in_at, report.duration)
                .map(|()| report)
                .map_err(|error| input::cut_sentence(&error))
        })
        .and_then(|report| {
            library::replace_video(entry, &kept, |sidecar| plan.apply(sidecar, report.duration))
                .map_err(|error| cut_sentence(&error))
        });
    if cut.is_err() {
        remove_temp(&kept);
        input::remove_beside(&kept);
    }
    let entry = cut?;
    save_picture(&entry);
    Ok(entry)
}

/// Removes the video a save wrote before it failed.
fn remove_temp(video: &Path) {
    if let Err(error) = std::fs::remove_file(video)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "editor: a save's unfinished video stays in the clip's folder");
    }
}

/// Reads the kept part back before it takes the clip's place: it opens, is complete, and holds
/// the frames, the length and the sound tracks the trim reported.
fn check_cut(kept: &Path, report: &bsp_media::TrimReport) -> Result<(), String> {
    let wrong = |what: &str| {
        tracing::warn!("editor: the kept part read back wrong ({what}); the clip stays whole");
        "The kept part did not read back as it was written, so the clip was left as it is. \
         Check the drive and try again."
            .to_owned()
    };
    let probe = bsp_media::probe(kept).map_err(|error| wrong(&error.to_string()))?;
    let tracks = report.audio_samples.iter().filter(|samples| **samples > 0).count();
    if probe.truncated || probe.video.is_none() {
        Err(wrong("no complete video"))
    } else if probe.frames != report.frames {
        Err(wrong("the frame count"))
    } else if probe.duration != report.duration {
        Err(wrong("the length"))
    } else if probe.audio.len() != tracks {
        Err(wrong("the sound tracks"))
    } else {
        Ok(())
    }
}

/// The plain reason the swap of a cut failed (UW-03).
fn cut_sentence(error: &io::Error) -> String {
    tracing::warn!(%error, "editor: the clip's video was not replaced");
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION and ERROR_UNABLE_TO_REMOVE_REPLACED, which
    // `ReplaceFileW` gives for a video held open without the share to delete it.
    let is_held = matches!(error.raw_os_error(), Some(32 | 33 | 1175));
    if is_held {
        "Another program has the clip open. Close it there and try again.".to_owned()
    } else if library::VideoChanged::is(error) {
        "The clip changed while it was cut. Open it again and cut it once more.".to_owned()
    } else {
        write_sentence(error)
    }
}

/// A clip's picture beside it, as the recorder writes one at save
/// (`bsp_store::library::picture`), so its card shows without a decode: a new clip's, and a cut
/// clip's again. A failure only logs: the library makes the picture on the card's first view.
fn save_picture(entry: &ClipEntry) {
    let stamp = Stamp::of(entry);
    let Moment { at, earliest } = stamp.moment;
    let written = ui_player::stills::thumbnail(&entry.video_path, at, earliest, PICTURE_WIDTH)
        .map_err(|error| error.to_string())
        .and_then(|image| {
            picture::encode(image.width, image.height, &image.pixels, stamp)
                .and_then(|jpeg| picture::write_picture(&entry.video_path, &jpeg))
                .map_err(|error| error.to_string())
        });
    if let Err(error) = written {
        tracing::warn!(%error, "editor: no picture saved with the trimmed clip");
    }
}

/// The plain reason a trimmed save failed (UW-03).
fn save_sentence(error: &MediaError) -> String {
    tracing::warn!(%error, "editor: trimmed save failed");
    let MediaError::Io { source, .. } = error else {
        return "The original clip is damaged, so its trimmed copy could not be made.".to_owned();
    };
    // ERROR_DISK_FULL and ERROR_HANDLE_DISK_FULL.
    let is_full = source.kind() == io::ErrorKind::StorageFull
        || matches!(source.raw_os_error(), Some(39 | 112));
    if is_full {
        return "The drive is full. Free some space and try again.".to_owned();
    }
    match source.kind() {
        io::ErrorKind::NotFound => {
            "The original clip is gone from its folder. Move it back and try again.".to_owned()
        }
        io::ErrorKind::PermissionDenied => {
            "Windows did not let Backspin write into the clip's folder.".to_owned()
        }
        _ => "Backspin could not write the trimmed clip. Check the drive and try again.".to_owned(),
    }
}
