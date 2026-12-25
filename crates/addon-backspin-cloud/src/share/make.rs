//! Making the file a link plays and bringing it to the cloud, for one job ([`Maker`]).
//!
//! - **Whether a file is made.** A browser plays the first audio track alone, and a recording's
//!   file is one of fragments. So Original takes the clip as it lies in the cloud when it has one
//!   audio track at most and is no recording; else the exporter writes the same picture bytes with
//!   the sound mixed. A smaller copy is made by the exporter, unless the clip is already what it
//!   would be ([`is_already`]).
//! - **A clip only in the cloud** is downloaded into the job's folder first when a file is made
//!   of it; to be shared as it lies there, only its index and its keyframes are read.
//! - **The job's folder** ([`WorkFolder`]) holds everything the job writes on this PC and goes with
//!   the job, however it ends; [`clear_left_folders`] takes the ones of a program that crashed.
//! - **An upload that does not finish** is cleared at the service, so it holds no space. A finished
//!   object is in the book before the link is (`super::book`, Leftovers).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bsp_addon_kit::copies::own::{FilmStrip, Hands, Told};
use bsp_addon_kit::export::{Exporter, NotMade, export};
use bsp_cloud::journal::Journal;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::{Problem, Session, Target as _};
use bsp_cloud::transfer::{FileUpload, Transfer, TransferError};
use bsp_cloud::wait::Wait as _;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_ipc::{ExportFailure, ExportJob, SoundAsk, VideoAsk};
use bsp_media::Mp4File;
use bsp_media::codec::av1::Chroma;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Limit, Picture, RateCap, RateControl, Recode};
use bsp_model::units::Bitrate;
use bsp_store::library::{ClipEntry, picture};

use super::book::Book;
use super::details::{Played, Plays, Shape, video_of};
use super::{Quality, facts_of};
use crate::addon::BACKSPIN_CLOUD;
use crate::target::{CloudTarget, Ways};

/// The pictures of a preview strip and their widest (the service's bounds are 60 and 320).
const PREVIEWS: u32 = 20;
const PREVIEW_WIDTH: u32 = 320;
/// The one mixed sound track.
const SOUND: Bitrate = Bitrate::from_kbps(192);
/// What a job says that the user stopped.
pub(super) const STOPPED: &str = "No link was made.";

/// The folder of one job (module doc), removed when dropped.
struct WorkFolder(PathBuf);

impl WorkFolder {
    fn make(under: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let folder = Self(under.join(NEXT.fetch_add(1, Ordering::Relaxed).to_string()));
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

/// Removes the job folders a program that crashed left `under`; none runs yet.
pub(super) fn clear_left_folders(under: &Path) {
    if let Err(error) = fs::remove_dir_all(under)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("What an earlier link left on this PC stays: {error}");
    }
}

/// Whether the clip of `entry` is already what `recode` would make of it, in a picture every
/// browser plays (8 bits and 4:2:0).
fn is_already(entry: &ClipEntry, file: &Mp4File, recode: &Recode) -> bool {
    let Some(video) = video_of(file) else { return false };
    let info = video.config.info();
    info.bit_depth == 8
        && info.chroma == Chroma::Yuv420
        && recode.gains_nothing(video.config.codec(), &facts_of(entry))
}

/// What the exporter is asked for a copy by `recode`: a preset's values, because a re-encode is
/// for a library clip and refuses 4:4:4, which a copy for a browser gives up.
fn ask_of(recode: &Recode) -> VideoAsk {
    let Recode { codec, rate, lines, fps } = *recode;
    let RateControl::Bitrate(rate) = rate else {
        return VideoAsk::Recode { codec, rate, lines, fps };
    };
    let picture =
        Picture::ALL.into_iter().find(|picture| lines.is_some() && picture.lines() == lines);
    let frame_rate = RateCap::ALL.into_iter().find(|cap| fps.is_some() && cap.fps() == fps);
    VideoAsk::Preset {
        codec,
        limit: Limit::Bitrate(rate),
        picture: picture.unwrap_or(Picture::Source),
        frame_rate: frame_rate.unwrap_or(RateCap::Source),
    }
}

/// Whether a browser gets all of `file` (module doc, Whether a file is made).
fn is_for_browsers(file: &Mp4File) -> bool {
    file.audio_tracks().count() <= 1 && !file.is_fragmented()
}

/// `told` for the part `from` to `to`, in percent, of the whole job.
fn part_of(told: &Told, (from, to): (u64, u64)) -> impl Fn(u64, u64) + Send + Sync + use<> {
    let told = Arc::clone(told);
    move |done, total| {
        let total = total.max(1);
        let share = u128::from(to - from) * 100 * u128::from(done.min(total)) / u128::from(total);
        told(from * 100 + u64::try_from(share).unwrap_or(0), 10_000);
    }
}

/// What a finished job has for its link.
pub(super) struct Ready {
    pub(super) played: Played,
    /// The clip after the job's own upload of it.
    pub(super) entry: ClipEntry,
}

/// The making of one link's file (module doc).
pub(super) struct Maker<'a> {
    pub(super) ways: &'a Ways,
    pub(super) exporter: &'a dyn Exporter,
    pub(super) film_strip: FilmStrip,
    pub(super) book: &'a Book,
    pub(super) account: &'a TargetId,
    pub(super) hands: &'a Hands<'a>,
    /// The folder the jobs' folders lie in.
    pub(super) folder: &'a Path,
}

impl Maker<'_> {
    /// Makes and uploads what a link to the clip of `entry` in `quality` needs. The objects it
    /// made are in `extras` whatever comes of it, for the caller to give up.
    pub(super) fn make(
        &self,
        entry: &ClipEntry,
        quality: Quality,
        extras: &mut Vec<String>,
    ) -> Result<Ready, String> {
        let work = WorkFolder::make(self.folder)
            .map_err(|error| format!("The link's file could not be begun: {error}."))?;
        let file = self.hands.open(entry)?;
        let is_as_it_lies = is_for_browsers(&file)
            && quality.recode().is_none_or(|recode| is_already(entry, &file, &recode));
        if is_as_it_lies {
            self.as_it_lies(entry, (quality, file), &work, extras)
        } else {
            drop(file);
            self.a_new_file(entry, quality, &work, extras)
        }
    }

    /// The clip's own object plays.
    fn as_it_lies(
        &self,
        entry: &ClipEntry,
        (quality, file): (Quality, Mp4File),
        work: &WorkFolder,
        extras: &mut Vec<String>,
    ) -> Result<Ready, String> {
        let shape = Shape::of(&file).ok_or(UNKNOWN)?;
        let strip = self.strip(&file);
        // Its upload may take the video off this PC, which an open file would hold here.
        drop(file);
        let mut entry = entry.clone();
        if self.copy(&entry).is_none() {
            self.hands
                .send_clip(entry.id)
                .map_err(|why| if self.hands.stop.stopped() { STOPPED.to_owned() } else { why })?;
            entry = self.hands.entry(entry.id)?;
        }
        let copy = self.copy(&entry).ok_or("The clip was not uploaded, so no link was made.")?;
        let preview = self.preview(entry.id, strip, work, extras);
        let played = Played {
            object_id: copy.object.clone(),
            poster_id: copy.sibling("jpg"),
            preview_count: if preview.is_some() { PREVIEWS } else { 0 },
            preview_id: preview,
            quality: Plays::of(quality),
            shape,
        };
        Ok(Ready { played, entry })
    }

    /// The checked copy of the clip as its video is now.
    fn copy(&self, entry: &ClipEntry) -> Option<CloudCopy> {
        let copy = CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, self.account)?;
        let is_now = !entry.video_path.exists() || copy.matches_video(entry.size, entry.modified);
        (copy.verified && is_now).then_some(copy)
    }

    /// The exporter makes the file, which goes up beside the clip's own.
    fn a_new_file(
        &self,
        entry: &ClipEntry,
        quality: Quality,
        work: &WorkFolder,
        extras: &mut Vec<String>,
    ) -> Result<Ready, String> {
        let told = self.hands.told;
        let is_here = entry.video_path.exists();
        let source = if is_here {
            entry.video_path.clone()
        } else {
            let source = work.0.join("clip.mp4");
            self.hands.download(entry, &source, &part_of(told, (0, 25)))?;
            source
        };
        let made = work.0.join("link.mp4");
        let video = quality.recode().map_or(VideoAsk::Keep, |recode| ask_of(&recode));
        let job = ExportJob {
            source,
            destination: made.clone(),
            range: None,
            video,
            sound: SoundAsk::Mix { bitrate: SOUND, gains: Vec::new() },
            overlay: None,
        };
        let from = if is_here { 0 } else { 25 };
        let heard = part_of(told, (from, 60));
        export((self.exporter, self.hands.in_front()), &work.0, &job, (self.hands.stop, &heard))
            .map_err(|why| not_made(why, quality))?;
        let file = Mp4File::open(&made)
            .map_err(|error| format!("The link's file could not be read: {error}."))?;
        let shape = Shape::of(&file).ok_or(UNKNOWN)?;
        let strip = self.strip(&file);
        drop(file);
        let up = part_of(told, (60, 100));
        let name = format!("{}/{} (link).mp4", entry.sidecar.game_name, stem(entry));
        let object = self.upload(entry.id, (&made, &name), (Box::new(up), work), extras)?;
        let preview = self.preview(entry.id, strip, work, extras);
        let picture = picture::picture_path(&entry.video_path);
        let poster = match self.copy(entry).and_then(|copy| copy.sibling("jpg")) {
            Some(poster) => Some(poster),
            None if picture.is_file() => {
                self.picture(entry.id, (&picture, "link picture.jpg"), work, extras)
            }
            None => None,
        };
        let played = Played {
            object_id: object,
            poster_id: poster,
            preview_count: if preview.is_some() { PREVIEWS } else { 0 },
            preview_id: preview,
            quality: Plays::of(quality),
            shape,
        };
        Ok(Ready { played, entry: entry.clone() })
    }

    /// The preview strip of `file`; none while a game is in front, whose graphics card it would
    /// take.
    fn strip(&self, file: &Mp4File) -> Option<Vec<u8>> {
        if self.hands.in_front().is() {
            return None;
        }
        (self.film_strip)(file, (PREVIEWS, PREVIEW_WIDTH))
    }

    /// Uploads the preview strip, when there is one.
    fn preview(
        &self,
        clip: ClipId,
        strip: Option<Vec<u8>>,
        work: &WorkFolder,
        extras: &mut Vec<String>,
    ) -> Option<String> {
        let file = work.0.join("preview.jpg");
        if let Err(error) = fs::write(&file, strip?) {
            tracing::info!("The link gets no preview strip: {error}");
            return None;
        }
        self.picture(clip, (&file, "link preview.jpg"), work, extras)
    }

    /// Uploads a picture of the link's page, which works without it.
    fn picture(
        &self,
        clip: ClipId,
        file: (&Path, &str),
        work: &WorkFolder,
        extras: &mut Vec<String>,
    ) -> Option<String> {
        let sent = self.upload(clip, file, (Box::new(|_done, _total| {}), work), extras);
        sent.map_err(|why| tracing::info!("The link's page lacks a picture: {why}")).ok()
    }

    /// Uploads the file `path` as an object of its own, named `name`; its id. The journal lies in
    /// `work`.
    fn upload(
        &self,
        clip: ClipId,
        (path, name): (&Path, &str),
        (told, work): (bsp_cloud::pace::Told, &WorkFolder),
        extras: &mut Vec<String>,
    ) -> Result<String, String> {
        let target = Arc::new(CloudTarget::new(self.ways.clone()));
        let hung = Arc::downgrade(&target);
        self.hands.stop.on_stop(move || {
            if let Some(target) = hung.upgrade() {
                target.hang_up();
            }
        });
        let journal = work.0.join("upload.json");
        let pace = Pace::free(self.hands.clock().as_ref(), self.hands.stop);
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
                self.book.begin(self.account, &uploaded.remote.object);
                extras.push(uploaded.remote.object.clone());
                Ok(uploaded.remote.object)
            }
            Err(error) => {
                self.clear(&journal);
                Err(not_sent(&error))
            }
        }
    }

    /// Clears the upload of `journal` at the service (module doc, An upload that does not finish),
    /// on calls of its own: the stop hung up the others.
    fn clear(&self, journal: &Path) {
        let Some(upload) = Journal::load(journal).and_then(|journal| journal.upload_id) else {
            return;
        };
        let session = Session {
            object: upload.clone(),
            upload_id: Some(upload),
            held: Vec::new(),
            checksum: false,
        };
        if let Err(error) = CloudTarget::new(self.ways.clone()).abort(&session) {
            tracing::info!("An unfinished file of a link stays until it runs out: {error}");
        }
    }
}

/// What a clip says whose stream has no name a browser knows.
const UNKNOWN: &str = "This clip's video cannot be played in a browser.";

fn stem(entry: &ClipEntry) -> String {
    let stem = entry.video_path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

fn not_sent(error: &TransferError) -> String {
    match error {
        TransferError::Stopped => STOPPED.to_owned(),
        TransferError::Target(error) if error.is(Problem::Full) => {
            "Your storage is full, so no link was made. Make room or get more space.".to_owned()
        }
        error => format!("The link's file was not uploaded: {error}."),
    }
}

/// Why the exporter made no file, and what helps.
fn not_made(why: NotMade, quality: Quality) -> String {
    let what = match why {
        NotMade::Stopped => return STOPPED.to_owned(),
        NotMade::Failed(ExportFailure::DiskFull) => {
            return "The disk is full, so the link's file could not be made.".to_owned();
        }
        NotMade::Failed(ExportFailure::TenBit) => {
            "This clip is in HDR, which not every device plays."
        }
        NotMade::Failed(
            ExportFailure::Undecodable(_) | ExportFailure::NoEncoder | ExportFailure::NoCodec,
        ) => "Your graphics card cannot make this copy now.",
        NotMade::NoWorker | NotMade::Failed(_) | NotMade::Lost => {
            "The link's file could not be made."
        }
    };
    match quality {
        Quality::Original => what.to_owned(),
        Quality::High | Quality::Balanced | Quality::Small => {
            format!("{what} Share the clip in original quality instead.")
        }
    }
}
