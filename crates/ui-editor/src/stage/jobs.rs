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
//!   A clip with input data gets the cut of its track with it (`crate::input::Carried`), and the
//!   sidecar carries the overlay's look; the films it still shows come with it
//!   (`bsp_store::library::films`). A track that cannot be cut, and a sidecar, a track or a film that
//!   cannot be written, fail the save and leave no file. It is kept: an app that exits right after
//!   waits up to `EXIT_WAIT` for it; a cut-off trim leaves no file, the writer is atomic.
//! - **The parts of a split**: each a trimmed save, all from one opening of the recording
//!   (`bsp_media::Trimmer`), since opening one walks every fragment. A save finds its clip by the
//!   id in its plan: under the name the clip had then may lie another one.
//! - **Writes to a clip's own files** ([`Writes`]): rename, the favourite, labels, its
//!   own overlay with the files of its pictures, the removal of its input data, the cut of its video and the
//!   delete. They
//!   run one at a time in the order the user made them, each on the entry the previous one left (a
//!   rename moves the files the next write touches), so no write undoes another (UW-05).
//! - **The cut** ("Trim this clip"): `bsp_media::trim` writes the kept part into a temp file beside
//!   the clip's video, [`check_cut`] reads it back, and `bsp_store::library::cut_video` puts it
//!   in the video's place with the cut of the clip's input track and rewrites the sidecar, all of
//!   it or nothing; then the picture is made again and the file of a film goes of which nothing is left. A failure before the swap removes the temp file
//!   and leaves the clip as it was.
//!
//! - **The export with the overlay** ([`export`]; `crate::overlay_export`): the app's
//!   exporter writes the new video under the first free name, then the sidecar and the picture
//!   follow as for a trimmed save. It takes minutes, not milliseconds, so it has a thread of its
//!   own (`ui-export`) and never holds one of the two workers; it is not kept: an app that exits
//!   ends the export, which leaves no file. It finds its clip by the id as the saves do, but the
//!   worker then reads by the name: what it made while another clip had that one does not count.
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
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use bsp_i18n::{Kept, text};
use bsp_media::MediaError;
use bsp_model::clip::overlay::films::{FilmId, Films};
use bsp_model::clip::{InputOverlay, Label, Sidecar};
use bsp_model::ids::ClipId;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::films::shelf::Shelf;
use bsp_store::library::films::{self, Origin};
use bsp_store::library::picture::{self, Moment, PICTURE_WIDTH, Stamp};
use bsp_store::library::{self, ClipEntry, ClipName, DeleteOutcome, Trigger};
use ui_base::runtime::Spawner;

use crate::firsts::FirstKey;
use crate::input;
use crate::logic::export::{CutPlan, ExportPlan, OverlayExportPlan, take_others, written};
use crate::overlay_export::{ExportFailure, ExportWatch, Exporter, OverlayExport};
use crate::strips::{StripImage, StripKey};

use super::overlay::share;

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
    fn save_trimmed(&self, plan: ExportPlan, source: &Path) -> Result<ClipEntry, Kept>;
    /// Writes the clip of each plan from `source` beside it as [`ClipFiles::save_trimmed`] does,
    /// from one opening of the source, every sound track kept: a long recording's split. `made`
    /// hears each clip once it is written; the user's sentence when one fails, the clips before it
    /// kept.
    fn save_parts(
        &self,
        plans: Vec<ExportPlan>,
        source: &Path,
        made: &mut dyn FnMut(ClipEntry),
    ) -> Result<(), Kept>;
    /// Cuts the video of `entry` down to the kept part of `plan` and rewrites its sidecar and
    /// picture (module doc, The cut); the user's sentence when it fails, the clip then as it was
    /// (UW-03).
    fn cut(&self, entry: &ClipEntry, plan: &CutPlan) -> Result<ClipEntry, Kept>;
    /// "Remove input data": deletes the companion file of `entry` for good, on the clip's copies
    /// too; the clip's video and its look stay (`bsp_store::library::input::remove_input`).
    fn remove_input(&self, entry: &ClipEntry) -> io::Result<ClipEntry>;
    /// Keeps `png` as the file of the new picture `id` beside the video of `entry`
    /// (`bsp_store::library::films::take`).
    fn add_film(&self, entry: &ClipEntry, id: FilmId, png: &[u8]) -> io::Result<()>;
    /// Has the files of `films` beside the video of `entry`, from the looks of the settings, before its own look
    /// names them (`bsp_store::library::films::shelf`).
    fn give_films(&self, entry: &ClipEntry, films: &Films) -> io::Result<()>;
    /// Has the files of `films`, which lie beside the video of `entry`, for the looks of the settings too.
    fn share_films(&self, entry: &ClipEntry, films: &Films) -> io::Result<()>;
    /// Deletes the files of `films` beside the video of `entry`, but for one its look names
    /// (`bsp_store::library::films::remove`).
    fn remove_films(&self, entry: &ClipEntry, films: &[FilmId]) -> io::Result<ClipEntry>;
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

/// The editor's writes on the disk (module doc).
pub struct DiskFiles {
    /// The app's hold of the library, which knows where a clip is by now and hears of each write.
    pub library: Arc<Catalogue>,
    /// The files of the pictures many clips show.
    pub shelf: Shelf,
    /// The export with the overlay.
    pub export: Exporter,
}

impl ClipFiles for DiskFiles {
    fn update_sidecar(
        &self,
        entry: &ClipEntry,
        change: &mut dyn FnMut(&mut Sidecar),
    ) -> io::Result<ClipEntry> {
        library::update_sidecar(&self.library, entry, change)
    }

    fn rename(&self, entry: &ClipEntry, title: &str) -> io::Result<ClipEntry> {
        library::rename(&self.library, entry, title)
    }

    fn delete(&self, entries: &[ClipEntry], trigger: Trigger<'_>) -> io::Result<DeleteOutcome> {
        Ok(library::delete_clips(&self.library, entries, trigger))
    }

    fn save_trimmed(&self, plan: ExportPlan, source: &Path) -> Result<ClipEntry, Kept> {
        let mut source = Source::open(&self.library, source, &plan)?;
        let entry = run_save(&mut source, plan)?;
        // The clip may have a look of its own only since a moment, with no file of it beside the clip yet.
        if let Err(error) = self.give_films(&entry, entry.sidecar.films()) {
            tracing::warn!(%error, "editor: a picture of the saved clip is missing");
        }
        Ok(entry)
    }

    fn save_parts(
        &self,
        plans: Vec<ExportPlan>,
        source: &Path,
        made: &mut dyn FnMut(ClipEntry),
    ) -> Result<(), Kept> {
        let Some(first) = plans.first() else { return Ok(()) };
        let mut source = Source::open(&self.library, source, first)?;
        for mut plan in plans {
            plan.keep_audio = vec![true; source.video.audio_tracks()];
            made(run_save(&mut source, plan)?);
        }
        Ok(())
    }

    fn cut(&self, entry: &ClipEntry, plan: &CutPlan) -> Result<ClipEntry, Kept> {
        run_cut(&self.library, entry, plan)
    }

    fn remove_input(&self, entry: &ClipEntry) -> io::Result<ClipEntry> {
        library::input::remove_input(&self.library, entry)
    }

    fn add_film(&self, entry: &ClipEntry, id: FilmId, png: &[u8]) -> io::Result<()> {
        films::take(&self.library, entry, (id, Origin::Made(png)), &|_| true)
    }

    fn give_films(&self, entry: &ClipEntry, films: &Films) -> io::Result<()> {
        self.shelf.give(&self.library, entry, films)
    }

    fn share_films(&self, entry: &ClipEntry, films: &Films) -> io::Result<()> {
        self.shelf.take(&self.library, entry, films)
    }

    fn remove_films(&self, entry: &ClipEntry, films: &[FilmId]) -> io::Result<ClipEntry> {
        films::remove(&self.library, entry, films);
        Ok(entry.clone())
    }

    fn export_overlay(
        &self,
        plan: OverlayExportPlan,
        source: &Path,
        watch: &ExportWatch,
    ) -> Result<ClipEntry, ExportFailure> {
        let clip = plan.sidecar.source_clip.unwrap_or(plan.sidecar.id);
        let now = self.library.find(clip, source).ok_or_else(|| {
            tracing::warn!("editor: clip {clip} is gone before its export");
            ExportFailure::Source
        })?;
        // Held until the clip stands there.
        let name = ClipName::take(&plan.dir, &plan.stem).map_err(|error| {
            tracing::warn!(%error, "editor: no name for the export");
            ExportFailure::NoName
        })?;
        let source = now.entry.video_path;
        let job = OverlayExport { clip, source, name, overlay: plan.overlay };
        let exported = (self.export)(&job, watch);
        watch.ended();
        let mut sidecar = plan.sidecar;
        sidecar.duration = exported?.duration;
        // The worker goes by the name.
        if library::is_anothers(&job.source, clip) {
            tracing::warn!("editor: another clip got the name of clip {clip} during its export");
            remove_temp(job.name.video());
            return Err(ExportFailure::Renamed);
        }
        let entry = library::write_new(&self.library, &sidecar, job.name.video());
        let entry = entry.map_err(|error| {
            tracing::warn!(%error, "editor: the exported clip's sidecar was not written");
            ExportFailure::Details
        })?;
        save_picture(&self.library, &entry);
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
        result: Result<Box<ClipEntry>, Kept>,
    },
    Wrote {
        id: ClipId,
        op: OpKind,
        result: Result<Written, Kept>,
    },
    /// "Save with overlay" of the clip `source` ended.
    Exported {
        source: ClipId,
        result: Result<Box<ClipEntry>, ExportFailure>,
    },
    /// The files of a clip's look are there for others ([`share`](super::overlay::share)).
    Shared(share::Shared),
    /// The open clip's input track was opened (`crate::input`).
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
    Label(Label),
    /// Deleted for good, after the label, if any.
    Delete(Option<Label>),
    /// The clip's own overlay; `None` takes it away, and the clip follows its game's again.
    Overlay(Option<Box<InputOverlay>>),
    /// The files of these pictures go, unless the clip's look names one again.
    Films(Vec<FilmId>),
    /// "Remove input data": the clip's companion file goes.
    RemoveInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Rename,
    Favourite,
    Cut,
    Label,
    Delete,
    Overlay,
    Films,
    RemoveInput,
}

impl Op {
    fn kind(&self) -> OpKind {
        match self {
            Self::Rename(_) => OpKind::Rename,
            Self::Favourite(_) => OpKind::Favourite,
            Self::Cut(_) => OpKind::Cut,
            Self::Label(_) => OpKind::Label,
            Self::Delete(_) => OpKind::Delete,
            Self::Overlay(_) => OpKind::Overlay,
            Self::Films(_) => OpKind::Films,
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

    /// Takes the result of the running write: the newest entry of its clip is the one it left.
    pub fn finished(
        &mut self,
        id: ClipId,
        result: &Result<Written, Kept>,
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

fn write(entry: &ClipEntry, op: Op, files: &dyn ClipFiles) -> Result<Written, Kept> {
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
        Op::Label(label) => labelled(entry, Some(label)).map(written),
        Op::Overlay(overlay) => {
            let given = overlay.as_ref().map(|own| files.give_films(entry, &own.films));
            given.unwrap_or(Ok(())).and_then(|()| {
                let change = &mut |sidecar: &mut Sidecar| {
                    sidecar.overlay = overlay.as_deref().cloned();
                };
                files.update_sidecar(entry, change).map(written)
            })
        }
        Op::Films(gone) => files.remove_films(entry, &gone).map(written),
        Op::RemoveInput => files.remove_input(entry).map(written),
        Op::Delete(label) => labelled(entry, label)
            .and_then(|entry| files.delete(std::slice::from_ref(&entry), Trigger::Owner))
            .map(Written::Deleted),
    };
    result.map_err(|error| write_sentence(&error))
}

/// The plain reason a write to a clip's files failed (UW-03).
pub(super) fn write_sentence(error: &io::Error) -> Kept {
    match error.kind() {
        io::ErrorKind::AlreadyExists => text!("write.name_taken").into(),
        io::ErrorKind::InvalidInput => text!("write.name_empty").into(),
        io::ErrorKind::NotFound => text!("write.gone").into(),
        io::ErrorKind::PermissionDenied => text!("write.denied").into(),
        // Another part of the app needs the clip as it is, and says why.
        io::ErrorKind::ResourceBusy if error.get_ref().is_some() => error.to_string().into(),
        _ => text!("write.unwritten").into(),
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

/// Writes the trimmed clip of `plan` from `source` and its sidecar through `files`. What others
/// wrote into the clip of `source` until now goes along: its file has it a moment before the stage
/// hears of it, and the user may save in that moment.
pub fn save(
    (source_id, source): (ClipId, &Path),
    mut plan: ExportPlan,
    files: &Arc<dyn ClipFiles>,
    (spawner, done): (&Spawner, &Sender<Done>),
) {
    let (source, done, files) = (source.to_path_buf(), done.clone(), Arc::clone(files));
    spawner.spawn_kept(move || {
        take_newest(&mut plan.sidecar, (source_id, &source));
        let result = files.save_trimmed(plan, &source).map(Box::new);
        // The editor is gone when nobody listens; the new clip is on disk and the next scan
        // finds it.
        let _editor_gone = done.send(Done::Saved { source: source_id, result });
    });
}

/// Runs the export of `plan` from `source` through `files` on a thread of its own (module doc);
/// `wake` repaints the page when it has ended. What others wrote goes along as in [`save`].
pub fn export(
    (source_id, source): (ClipId, &Path),
    mut plan: OverlayExportPlan,
    (files, watch): (&Arc<dyn ClipFiles>, &Arc<ExportWatch>),
    (wake, done): (egui::Context, &Sender<Done>),
) {
    let (source, files, watch) = (source.to_path_buf(), Arc::clone(files), Arc::clone(watch));
    let (ended, failed) = (done.clone(), done.clone());
    let work = move || {
        ui_base::platform::lower_thread_priority();
        take_newest(&mut plan.sidecar, (source_id, &source));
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

/// Gives the new clip's `sidecar` what others keep in the file of the clip `id` at `source` now
/// ([`save`]).
fn take_newest(sidecar: &mut Sidecar, (id, source): (ClipId, &Path)) {
    match library::read_entry(source) {
        Ok(entry) if entry.id == id => take_others(sidecar, &entry.sidecar),
        // It has another name by now.
        Ok(_) => {}
        // The stage's own picture of the clip stands.
        Err(error) => tracing::warn!(%error, "editor: the saved clip's details were not read"),
    }
}

/// The clip that parts are saved of, opened once for all of them.
struct Source<'l> {
    library: &'l Catalogue,
    /// The clip, and where its video was.
    clip: (ClipId, PathBuf),
    video: bsp_media::Trimmer,
    input: input::Carried,
}

impl<'l> Source<'l> {
    /// The clip `plan` saves a part of, whose video was at `video`.
    fn open(library: &'l Arc<Catalogue>, video: &Path, plan: &ExportPlan) -> Result<Self, Kept> {
        // Every plan names the clip it is of.
        let clip = plan.sidecar.source_clip.unwrap_or(plan.sidecar.id);
        let at = (clip, video.to_owned());
        let mut input = input::Carried::of(Arc::clone(library), clip, video);
        let opened = input.source.video().map_err(|source| MediaError::Io {
            action: "open",
            path: video.to_owned(),
            source,
        });
        let video = opened.and_then(|(file, path)| bsp_media::Trimmer::of_file(file, path));
        let video = video.map_err(|error| save_sentence(&error))?;
        Ok(Self { library, clip: at, video, input })
    }
}

/// [`DiskFiles::save_trimmed`]: the name is held until the clip stands there with its sidecar.
fn run_save(source: &mut Source<'_>, plan: ExportPlan) -> Result<ClipEntry, Kept> {
    let name = ClipName::take(&plan.dir, &plan.stem).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => Kept::from(text!("write.trim_names")),
        _ => save_sentence(&MediaError::Io {
            action: "create",
            path: plan.dir.clone(),
            source: error,
        }),
    })?;
    let dst = name.video();
    let report = source
        .video
        .cut(dst, plan.in_at, plan.out_at, &plan.keep_audio)
        .map_err(|error| save_sentence(&error))?;
    let part = source.input.cut(dst, plan.in_at, report.duration).map_err(|error| {
        remove_temp(dst);
        input::cut_sentence(&error)
    })?;
    let mut sidecar = plan.sidecar;
    written(&mut sidecar, &report);
    let from = (source.clip.0, source.clip.1.as_path());
    let films = films::give(source.library, from, (sidecar.films(), dst));
    let films = films.map_err(|source| {
        remove_temp(dst);
        save_sentence(&MediaError::Io { action: "write", path: dst.to_owned(), source })
    })?;
    let input = (&mut source.input.source, part);
    let entry = library::input::write_new_with(&sidecar, dst, input).map_err(|error| {
        tracing::warn!(%error, "editor: the trimmed clip's sidecar was not written");
        remove_temp(dst);
        Kept::from(text!("write.trim_details"))
    })?;
    films.stay();
    save_picture(source.library, &entry);
    Ok(entry)
}

/// [`DiskFiles::cut`] (module doc, The cut).
fn run_cut(library: &Arc<Catalogue>, entry: &ClipEntry, plan: &CutPlan) -> Result<ClipEntry, Kept> {
    let source = entry.video_path.as_path();
    let kept = bsp_store::atomic::temp_path(source).map_err(|error| cut_sentence(&error))?;
    let cut = bsp_media::trim(source, &kept, plan.in_at, plan.out_at, &plan.keep_audio)
        .map_err(|error| save_sentence(&error))
        .and_then(|report| check_cut(&kept, &report).map(|()| report))
        .and_then(|report| {
            let part = input::Carried::of(Arc::clone(library), entry.id, source)
                .cut(&kept, plan.in_at, report.duration)
                .map_err(|error| input::cut_sentence(&error))?;
            let change = |sidecar: &mut Sidecar| plan.apply(sidecar, &report);
            library::cut_video(library, entry, (&kept, part), change)
                .map_err(|error| cut_sentence(&error))
        });
    if cut.is_err() {
        remove_temp(&kept);
    }
    let films: Vec<_> = entry.sidecar.films().ids().collect();
    let entry = cut?;
    films::remove(library, &entry, &films);
    save_picture(library, &entry);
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
fn check_cut(kept: &Path, report: &bsp_media::TrimReport) -> Result<(), Kept> {
    let wrong = |what: &str| {
        tracing::warn!("editor: the kept part read back wrong ({what}); the clip stays whole");
        Kept::from(text!("write.read_back"))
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
fn cut_sentence(error: &io::Error) -> Kept {
    tracing::warn!(%error, "editor: the clip's video was not replaced");
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION and ERROR_UNABLE_TO_REMOVE_REPLACED, which
    // `ReplaceFileW` gives for a video held open without the share to delete it.
    let is_held = matches!(error.raw_os_error(), Some(32 | 33 | 1175));
    if is_held {
        Kept::from(text!("write.held"))
    } else if library::VideoChanged::is(error) {
        Kept::from(text!("write.changed"))
    } else {
        write_sentence(error)
    }
}

/// A clip's picture beside it, as the recorder writes one at save
/// (`bsp_store::library::picture`), so its card shows without a decode: a new clip's, and a cut
/// clip's again. A failure only logs: the library makes the picture on the card's first view.
fn save_picture(library: &Catalogue, entry: &ClipEntry) {
    let stamp = Stamp::of(entry);
    let Moment { at, earliest } = stamp.moment;
    let written = ui_player::stills::thumbnail(&entry.video_path, at, earliest, PICTURE_WIDTH)
        .map_err(|error| error.to_string())
        .and_then(|image| {
            picture::encode(image.width, image.height, &image.pixels, stamp)
                .and_then(|jpeg| {
                    picture::write_picture(library, entry.id, &entry.video_path, &jpeg)
                })
                .map_err(|error| error.to_string())
        });
    if let Err(error) = written {
        tracing::warn!(%error, "editor: no picture saved with the trimmed clip");
    }
}

/// The plain reason a trimmed save failed (UW-03).
fn save_sentence(error: &MediaError) -> Kept {
    tracing::warn!(%error, "editor: trimmed save failed");
    let MediaError::Io { source, .. } = error else {
        return text!("write.damaged").into();
    };
    // ERROR_DISK_FULL and ERROR_HANDLE_DISK_FULL.
    let is_full = source.kind() == io::ErrorKind::StorageFull
        || matches!(source.raw_os_error(), Some(39 | 112));
    if is_full {
        return text!("write.full").into();
    }
    match source.kind() {
        io::ErrorKind::NotFound => text!("write.source_gone").into(),
        io::ErrorKind::PermissionDenied => text!("write.folder_denied").into(),
        _ => text!("write.trim_unwritten").into(),
    }
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
pub(crate) mod tests;
