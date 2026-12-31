//! The files a public link plays ([`Maker`]), and which of them exist for a link alone
//! ([`LinkFiles`]). The link itself is the add-on's: it tells its service, and says as long as the
//! link lives which files it plays (`backspin_contract::storage::Storage::keeps`).
//!
//! - **Whether a file is made.** A browser plays the first audio track alone, and a recording's
//!   file is one of fragments. So Original takes the clip as it lies at the place when it has one
//!   audio track at most and is no recording; else the exporter writes the same picture bytes with
//!   the sound mixed. A smaller copy is made by the exporter, unless the clip is already what it
//!   would be ([`is_already`]).
//! - **4:4:4.** Firefox, Safari and phones play 4:2:0 alone, not 4:4:4 and not 4:2:2 either. So
//!   Original of a clip in another layout is encoded again in H.264 and 4:2:0, at the clip's own
//!   size, frame rate and bitrate.
//! - **What lies over the clip**, drawn by add-ons or a film, is part of the picture when the app shows it
//!   ([`Maker::layers`]): the app writes it into the job's folder, as for its own exports. Drawing it
//!   in takes a new picture, so Original of such a clip is encoded again as one in 4:4:4 is. An
//!   add-on that is off draws nothing.
//! - **A clip only at the place** is downloaded into the job's folder first when a file is made of
//!   it; to be played as it lies there, only its index and its keyframes are read.
//! - **The picture** a page shows is a file of its own, also where the clip's own lies there: that
//!   one goes when the clip gets another. A picture of the clip a link shows all the same, as one
//!   made elsewhere does, is the link's own from then on.
//! - **The job's folder** ([`WorkFolder`]) holds everything the job writes on this PC and goes with
//!   it, however it ends; [`clear_left_folders`] takes the ones of a program that crashed. No two
//!   have the same name, also not those of two runs of the host: the app may still write what the
//!   one before asked it for.
//! - **What is left over.** Each file is written down in `links.json` before anything else happens
//!   to it, and goes when no link plays it any more: one the add-on gives up, one it does not name
//!   any longer, and at the start each it does not name. So neither a crash nor a service that is
//!   away leaves a file in the user's space for good. An upload that does not finish is given up at
//!   once.
//!
//! No log names a link's file.

mod files;
mod quality;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use backspin_contract::storage::{Making, MakingStep, Published, Quality};
use bsp_cloud::journal::{self, Journal};
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::{Problem, Session, Target};
use bsp_cloud::transfer::{FileUpload, Transfer, TransferError};
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, Text, kept, text};
use bsp_ipc::{ExportFailure, ExportJob, SoundAsk, VideoAsk};
use bsp_media::Mp4File;
use bsp_model::addon::AddonId;
use bsp_model::clip::Films;
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;
use bsp_model::units::Bitrate;
use bsp_store::library::{ClipEntry, picture};
use bsp_store::{AppPaths, settings_file};

pub(super) use self::files::LinkFiles;
pub use self::files::keep_link_files;
pub use self::quality::plays;
use self::quality::{
    films_over, has_browser_chroma, is_already, is_for_browsers, recode_of, shape_of, video_ask,
};
use super::DrawsLayers;
use super::place::Way;
use crate::beside::StaysInUse;
use crate::copies::hands::{FilmStrip, Hands};
use crate::copies::sends::Upload;
use crate::export::{Exporter, NotMade, export};

/// Which objects at the place of `way` stay when a file goes in their place: a clip that gets another picture
/// leaves the one a link shows, which exists for that link alone from then on.
pub(super) fn stays_in_use(way: &Way, files: &Arc<LinkFiles>) -> Arc<StaysInUse> {
    let (keeps, place) = {
        let standing = way.standing();
        (standing.said.keeps.clone(), standing.target_id())
    };
    let files = Arc::clone(files);
    Arc::new(move |object| {
        let is_kept = keeps.iter().any(|own| own == object);
        if is_kept {
            files.made(&place, object);
        }
        is_kept
    })
}

/// The pictures of a preview strip and their widest (Backspin Cloud's bounds are 60 and 320).
const PREVIEWS: u32 = 20;
const PREVIEW_WIDTH: u32 = 320;
/// The one mixed sound track.
const SOUND: Bitrate = Bitrate::from_kbps(192);
/// What a job says that was stopped.
const STOPPED: Text = text!("links.stopped");
/// What a clip says whose stream has no name a browser knows.
const UNKNOWN: Text = text!("links.unknown");

/// The folder the jobs' folders lie in.
fn folder(paths: &AppPaths, addon: &AddonId) -> PathBuf {
    paths.addon_dir(addon).join("share")
}

/// The folder of one job (module doc), removed when dropped.
struct WorkFolder(PathBuf);

impl WorkFolder {
    fn make(under: &Path, now: WallTime) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}-{}-{count}", now.as_unix_millis(), std::process::id());
        let folder = Self(under.join(name));
        fs::create_dir_all(&folder.0)?;
        Ok(folder)
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            tracing::warn!("The folder of a link's file stays until the next start: {error}");
        }
    }
}

/// Removes the job folders a program that crashed left; none runs yet.
pub(super) fn clear_left_folders(paths: &AppPaths, addon: &AddonId) {
    if let Err(error) = fs::remove_dir_all(folder(paths, addon))
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("What an earlier link left on this PC stays: {error}");
    }
}

/// How far a job is: which step, and how much of that.
pub(super) struct Steps {
    told: Arc<dyn Fn(Making) + Send + Sync>,
    at: Mutex<Making>,
    /// The last percent that was told.
    last: AtomicU64,
}

impl Steps {
    pub(super) fn new(told: Arc<dyn Fn(Making) + Send + Sync>) -> Self {
        let first = Making { does: MakingStep::Preparing, at: 1, of: 1, part: 0.0 };
        Self { told, at: Mutex::new(first), last: AtomicU64::new(0) }
    }

    /// The job is at step `at` of `of`, which `does` that.
    fn begin(&self, does: MakingStep, (at, of): (u8, u8)) {
        let step = Making { does, at, of, part: 0.0 };
        *self.at.lock().unwrap_or_else(PoisonError::into_inner) = step;
        self.last.store(0, Ordering::Relaxed);
        (self.told)(step);
    }

    /// The clip's own upload goes like this; told when that changes.
    fn on_upload(&self, upload: Upload) {
        let does = match upload {
            Upload::Going(..) => MakingStep::Uploading,
            Upload::Held => MakingStep::Held,
        };
        let step = *self.at.lock().unwrap_or_else(PoisonError::into_inner);
        if step.does != does {
            self.begin(does, (step.at, step.of));
        }
        if let Upload::Going(done, total) = upload {
            self.on(done, total);
        }
    }

    /// The step has done `done` of `total`; told once per percent.
    pub(super) fn on(&self, done: u64, total: u64) {
        let step = *self.at.lock().unwrap_or_else(PoisonError::into_inner);
        let percent = done.min(total).saturating_mul(100).checked_div(total).unwrap_or(0);
        if self.last.swap(percent, Ordering::Relaxed) != percent {
            let part = f32::from(u8::try_from(percent).unwrap_or(100)) / 100.0;
            (self.told)(Making { part, ..step });
        }
    }
}

/// The pictures of a link's page, as far as there are any: it works without them.
struct Pictures {
    picture: Option<String>,
    preview: Option<String>,
}

impl Pictures {
    fn with(self, shape: Published) -> Published {
        let previews = if self.preview.is_some() { PREVIEWS } else { 0 };
        Published { picture: self.picture, preview: self.preview, previews, ..shape }
    }
}

/// The making of one link's files (module doc).
pub(super) struct Maker<'a> {
    pub(super) way: &'a Way,
    pub(super) paths: &'a AppPaths,
    pub(super) exporter: &'a dyn Exporter,
    pub(super) film_strip: FilmStrip,
    pub(super) layers: &'a DrawsLayers,
    pub(super) files: &'a LinkFiles,
    pub(super) account: &'a TargetId,
    pub(super) hands: &'a Hands<'a>,
    pub(super) steps: &'a Arc<Steps>,
}

impl Maker<'_> {
    /// Makes and uploads what a link to `clip` needs in `quality`. When it fails, what was made
    /// goes again.
    pub(super) fn make(&self, clip: ClipId, quality: Quality) -> Result<Published, Kept> {
        let entry = self.hands.entry(clip)?;
        let mut made = Vec::new();
        let mut published = self.made(&entry, quality, &mut made);
        if published.is_ok() && self.hands.stop.stopped() {
            published = Err(STOPPED.into());
        }
        if published.is_err() {
            self.files.give_up(&made);
        }
        published
    }

    fn made(
        &self,
        entry: &ClipEntry,
        quality: Quality,
        made: &mut Vec<String>,
    ) -> Result<Published, Kept> {
        let now = self.hands.clock().wall_now();
        let work = WorkFolder::make(&folder(self.paths, &self.way.id), now)
            .map_err(|error| kept!("links.not_begun", error = error.to_string()))?;
        let layers = self.layers(entry, &work)?;
        let file = self.hands.open(entry)?;
        let is_converted = quality == Quality::Original && !has_browser_chroma(&file);
        let is_as_it_lies = is_for_browsers(&file)
            && !is_converted
            && layers.is_none()
            && recode_of(quality).is_none_or(|recode| is_already(entry, &file, &recode));
        if is_as_it_lies {
            self.as_it_lies(entry, file, &work, made)
        } else {
            drop(file);
            let is_encoded = is_converted || layers.is_some();
            self.a_new_file(entry, (quality, layers, is_encoded), &work, made)
        }
    }

    /// The file with what lies over the clip; none when the user has it off, or there is nothing.
    fn layers(&self, entry: &ClipEntry, work: &WorkFolder) -> Result<Option<PathBuf>, Kept> {
        let settings = settings_file::load(self.paths).settings;
        let look = settings.overlay.of_clip(&entry.sidecar);
        if !look.on && films_over(self.paths, look, entry).next().is_none() {
            return Ok(None);
        }
        let file = work.0.join("layers.bin");
        match (self.layers)(entry.id, &file, self.hands.stop) {
            Ok(is_drawn) => Ok(is_drawn.then_some(file)),
            Err(_) if self.hands.stop.stopped() => Err(STOPPED.into()),
            Err(why) => Err(kept!("links.not_begun", error = why.text)),
        }
    }

    /// The clip's own object plays.
    fn as_it_lies(
        &self,
        entry: &ClipEntry,
        file: Mp4File,
        work: &WorkFolder,
        made: &mut Vec<String>,
    ) -> Result<Published, Kept> {
        let shape = shape_of(&file).ok_or(UNKNOWN)?;
        let steps = if self.copy(entry).is_none() { 2 } else { 1 };
        let first = if steps == 2 { MakingStep::Uploading } else { MakingStep::Linking };
        self.steps.begin(first, (1, steps));
        let strip = self.strip(&file);
        // Its upload may take the video off this PC, which an open file would hold here.
        drop(file);
        let mut entry = entry.clone();
        if self.copy(&entry).is_none() {
            let told = Arc::clone(self.steps);
            self.hands
                .send_clip(entry.id, Arc::new(move |upload| told.on_upload(upload)))
                .map_err(|why| if self.hands.stop.stopped() { STOPPED.into() } else { why })?;
            entry = self.hands.entry(entry.id)?;
            self.steps.begin(MakingStep::Linking, (steps, steps));
        }
        let copy = self.copy(&entry).ok_or(text!("links.not_uploaded"))?;
        let preview = self.preview(entry.id, strip, work, made);
        let pictures = Pictures { picture: copy.sibling("jpg"), preview };
        Ok(Published { video: copy.object, ..pictures.with(shape) })
    }

    /// The checked copy of the clip as its video is now.
    fn copy(&self, entry: &ClipEntry) -> Option<CloudCopy> {
        let copy = CloudCopy::on_addon(&entry.sidecar, self.way.id.as_str(), self.account)?;
        let is_now = !entry.video_path.exists() || copy.matches_video(entry.size, entry.modified);
        (copy.verified && is_now).then_some(copy)
    }

    /// The exporter makes the file, which goes up beside the clip's own.
    fn a_new_file(
        &self,
        entry: &ClipEntry,
        (quality, layers, is_encoded): (Quality, Option<PathBuf>, bool),
        work: &WorkFolder,
        made: &mut Vec<String>,
    ) -> Result<Published, Kept> {
        let told = self.hands.told;
        let is_here = entry.video_path.exists();
        // The last step is the add-on's: the link itself.
        let (fetched, steps) = if is_here { (0, 3) } else { (1, 4) };
        let source = if is_here {
            entry.video_path.clone()
        } else {
            let source = work.0.join("clip.mp4");
            self.steps.begin(MakingStep::Downloading, (1, steps));
            self.hands.download(entry, &source, told.as_ref())?;
            source
        };
        let destination = work.0.join("link.mp4");
        let video = video_ask(quality, entry, is_encoded);
        let does =
            if video == VideoAsk::Keep { MakingStep::Preparing } else { MakingStep::Encoding };
        self.steps.begin(does, (fetched + 1, steps));
        let job = ExportJob {
            source,
            destination: destination.clone(),
            range: None,
            video,
            sound: SoundAsk::Mix { bitrate: SOUND, gains: Vec::new() },
            layers,
        };
        let hears = (self.hands.stop, told.as_ref() as &dyn Fn(u64, u64));
        export((self.exporter, self.hands.in_front()), job, hears).map_err(|why| {
            let looks = settings_file::load(self.paths).settings.overlay;
            not_made(why, quality, &looks.of_clip(&entry.sidecar).films)
        })?;
        let file = Mp4File::open(&destination)
            .map_err(|error| kept!("links.not_read", error = error.to_string()))?;
        let shape = shape_of(&file).ok_or(UNKNOWN)?;
        let strip = self.strip(&file);
        drop(file);
        self.steps.begin(MakingStep::Uploading, (fetched + 2, steps));
        let sent = Arc::clone(told);
        let up = Box::new(move |done, total| sent(done, total));
        let stem = entry.video_path.file_stem().unwrap_or_default().to_string_lossy();
        let name = format!("{}/{stem} (link).mp4", entry.sidecar.game_name);
        let video = self.upload(entry.id, (&destination, &name), (up, work), made)?;
        self.steps.begin(MakingStep::Linking, (steps, steps));
        let preview = self.preview(entry.id, strip, work, made);
        let own = picture::picture_path(&entry.video_path);
        let picture = match self.copy(entry).and_then(|copy| copy.sibling("jpg")) {
            Some(picture) => Some(picture),
            None if own.is_file() => self.picture(entry.id, (&own, "link picture.jpg"), work, made),
            None => None,
        };
        let pictures = Pictures { picture, preview };
        let is_encoded = is_encoded || quality != Quality::Original;
        Ok(Published { video, is_encoded, ..pictures.with(shape) })
    }

    /// The preview strip of `file`; none while a game is in front, whose graphics card it would
    /// take.
    fn strip(&self, file: &Mp4File) -> Option<Vec<u8>> {
        if self.hands.in_front().is() {
            return None;
        }
        (self.film_strip)(file, (PREVIEWS, PREVIEW_WIDTH))
    }

    /// Uploads the preview strip; a link works without one.
    fn preview(
        &self,
        clip: ClipId,
        strip: Option<Vec<u8>>,
        work: &WorkFolder,
        made: &mut Vec<String>,
    ) -> Option<String> {
        let file = work.0.join("preview.jpg");
        match fs::write(&file, strip?) {
            Ok(()) => self.picture(clip, (&file, "link preview.jpg"), work, made),
            Err(error) => {
                tracing::info!("A link gets no preview strip: {error}");
                None
            }
        }
    }

    /// Uploads the picture `path`, named `name`; a link works without it.
    fn picture(
        &self,
        clip: ClipId,
        picture: (&Path, &str),
        work: &WorkFolder,
        made: &mut Vec<String>,
    ) -> Option<String> {
        let quiet = Box::new(|_done, _total| {});
        self.upload(clip, picture, (quiet, work), made)
            .map_err(|why| tracing::info!("A link lacks a picture: {}", why.source()))
            .ok()
    }

    /// Uploads the file `path` as an object of its own, named `name`; its id. The journal lies in
    /// `work`.
    fn upload(
        &self,
        clip: ClipId,
        (path, name): (&Path, &str),
        (told, work): (bsp_cloud::pace::Told, &WorkFolder),
        made: &mut Vec<String>,
    ) -> Result<String, Kept> {
        let target = self.way.target()?;
        hang_up_with(self.hands.stop, &target);
        let journal = work.0.join("upload.json");
        let pace = Pace::new(self.hands.clock().as_ref(), self.hands.stop);
        let progress = Progress::telling(told);
        let sent = Transfer::new(target.as_ref(), &pace, &progress).upload_file(&FileUpload {
            clip,
            target: self.account,
            path,
            name,
            journal: &journal,
            checksum: false,
        });
        match sent {
            Ok(uploaded) => {
                self.files.made(self.account, &uploaded.remote.object);
                made.push(uploaded.remote.object.clone());
                // The next file of this link starts without it: it names an upload that ended.
                if let Err(error) = journal::remove(&journal) {
                    tracing::debug!("The journal of a link's file stays: {error}");
                }
                Ok(uploaded.remote.object)
            }
            Err(error) => {
                self.abort(&journal);
                Err(not_sent(&error))
            }
        }
    }

    /// Gives up the upload of `journal` (module doc, What is left over), on calls of its own: the
    /// stop hung up the others.
    fn abort(&self, journal: &Path) {
        let Some(upload) = Journal::load(journal).and_then(|journal| journal.upload_id) else {
            return;
        };
        let session = Session {
            object: upload.clone(),
            upload_id: Some(upload),
            held: Vec::new(),
            checksum: false,
            over: None,
        };
        if let Ok(Err(error)) = self.way.target().map(|target| target.abort(&session)) {
            tracing::info!("An unfinished file of a link stays until it runs out: {error}");
        }
    }
}

/// Ends the calls of `target` when `stop` comes.
fn hang_up_with(stop: &StopSignal, target: &Arc<dyn Target>) {
    let hung = Arc::downgrade(target);
    stop.on_stop(move || {
        if let Some(target) = hung.upgrade() {
            target.hang_up();
        }
    });
}

fn not_sent(error: &TransferError) -> Kept {
    match error {
        TransferError::Stopped => STOPPED.into(),
        TransferError::Target(error) if error.is(Problem::Full) => kept!("links.full"),
        error => kept!("links.not_sent", error = error.words()),
    }
}

/// Why the exporter made no file, and what helps.
fn not_made(why: NotMade, quality: Quality, films: &Films) -> Kept {
    let what = match why {
        NotMade::Stopped => return STOPPED.into(),
        NotMade::Failed(ExportFailure::DiskFull) => return kept!("links.disk_full"),
        NotMade::Failed(
            ExportFailure::Undecodable(_) | ExportFailure::NoEncoder | ExportFailure::NoCodec,
        ) => text!("links.no_encoder"),
        NotMade::Failed(ExportFailure::Film(id)) => {
            return kept!("links.film", title = films.title(id).to_owned());
        }
        NotMade::NoWorker | NotMade::Failed(_) | NotMade::Lost => text!("links.failed"),
    };
    match quality {
        Quality::Original => what.into(),
        Quality::High | Quality::Balanced | Quality::Small => {
            kept!("links.original_instead", why = what)
        }
    }
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
